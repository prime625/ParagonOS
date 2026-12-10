//! Device-driver framework for ParagonOS.
//!
//! The registry is populated during single-core boot before the scheduler starts.
//! After initialization it is read-only. Drivers expose a small, language-neutral
//! byte-I/O interface; device-specific configuration can be added through ioctl
//! operations in later milestones.

pub mod uart;
pub mod virtio_blk;
pub mod display;
pub mod ramfb;
pub mod virtio_input;

use core::sync::atomic::{AtomicBool, Ordering};

pub const MAX_DEVICES: usize = 8;
pub const DEVICE_NAME_MAX: usize = 24;

pub const CLASS_SERIAL: u8 = 1;
pub const CLASS_BLOCK: u8 = 2;
pub const CLASS_INPUT: u8 = 3;
pub const CLASS_DISPLAY: u8 = 4;

pub const FLAG_CONSOLE: u32 = 1 << 0;
pub const FLAG_READABLE: u32 = 1 << 1;
pub const FLAG_WRITABLE: u32 = 1 << 2;

pub type DeviceId = u32;

/// Common operations every registered device may expose.
/// A zero-length read means that no data is currently available.
#[derive(Clone, Copy)]
pub struct DeviceOps {
    pub read: Option<fn(&mut [u8]) -> Result<usize, i64>>,
    pub write: Option<fn(&[u8]) -> Result<usize, i64>>,
    pub read_blocks: Option<fn(u64, &mut [u8]) -> Result<usize, i64>>,
    pub write_blocks: Option<fn(u64, &[u8]) -> Result<usize, i64>>,
}

#[derive(Clone, Copy)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub name: &'static str,
    pub class: u8,
    pub flags: u32,
}

#[derive(Clone, Copy)]
struct Device {
    info: DeviceInfo,
    ops: DeviceOps,
}

#[derive(Clone, Copy)]
struct Slot {
    device: Option<Device>,
}

impl Slot {
    const EMPTY: Self = Self { device: None };
}

static INITIALIZED: AtomicBool = AtomicBool::new(false);
static mut REGISTRY: [Slot; MAX_DEVICES] = [Slot::EMPTY; MAX_DEVICES];
static mut NEXT_ID: DeviceId = 1;

/// Register a device during boot. The registry becomes immutable after init().
pub fn register(
    name: &'static str,
    class: u8,
    flags: u32,
    ops: DeviceOps,
) -> Result<DeviceId, i64> {
    if INITIALIZED.load(Ordering::Acquire) {
        return Err(-16); // -EBUSY: registration phase has ended
    }
    if name.is_empty() || name.len() >= DEVICE_NAME_MAX || class == 0 {
        return Err(-22);
    }
    if ops.read.is_none() && ops.write.is_none()
        && ops.read_blocks.is_none() && ops.write_blocks.is_none() {
        return Err(-22);
    }

    unsafe {
        for slot in REGISTRY.iter() {
            if let Some(device) = slot.device {
                if device.info.name == name {
                    return Err(-17);
                }
            }
        }

        let index = match REGISTRY.iter().position(|slot| slot.device.is_none()) {
            Some(index) => index,
            None => return Err(-28),
        };
        let id = NEXT_ID;
        NEXT_ID = NEXT_ID.wrapping_add(1).max(1);
        REGISTRY[index].device = Some(Device {
            info: DeviceInfo { id, name, class, flags },
            ops,
        });
        Ok(id)
    }
}

/// Finish boot-time registration. Calls are idempotent.
pub fn finish_registration() {
    INITIALIZED.store(true, Ordering::Release);
}

fn find_device(id: DeviceId) -> Option<Device> {
    unsafe {
        for slot in REGISTRY.iter() {
            if let Some(device) = slot.device {
                if device.info.id == id {
                    return Some(device);
                }
            }
        }
    }
    None
}

pub fn get_info(id: DeviceId) -> Option<DeviceInfo> {
    find_device(id).map(|device| device.info)
}

pub fn find_by_name(name: &str) -> Option<DeviceInfo> {
    unsafe {
        for slot in REGISTRY.iter() {
            if let Some(device) = slot.device {
                if device.info.name == name {
                    return Some(device.info);
                }
            }
        }
    }
    None
}

pub fn device_read(id: DeviceId, output: &mut [u8]) -> Result<usize, i64> {
    let device = find_device(id).ok_or(-19)?; // -ENODEV
    let read = device.ops.read.ok_or(-25)?; // -ENOTTY / unsupported
    read(output)
}

pub fn device_write(id: DeviceId, input: &[u8]) -> Result<usize, i64> {
    let device = find_device(id).ok_or(-19)?;
    let write = device.ops.write.ok_or(-25)?;
    write(input)
}

/// Read whole sectors from a registered block device.
pub fn device_read_blocks(id: DeviceId, first_sector: u64, output: &mut [u8]) -> Result<usize, i64> {
    let device = find_device(id).ok_or(-19)?;
    let read = device.ops.read_blocks.ok_or(-25)?;
    read(first_sector, output)
}

/// Write whole sectors to a registered block device.
pub fn device_write_blocks(id: DeviceId, first_sector: u64, input: &[u8]) -> Result<usize, i64> {
    let device = find_device(id).ok_or(-19)?;
    let write = device.ops.write_blocks.ok_or(-25)?;
    write(first_sector, input)
}

fn pl011_read(output: &mut [u8]) -> Result<usize, i64> {
    let uart = uart::Uart;
    let mut count = 0;
    while count < output.len() {
        match uart.read_byte_nonblocking() {
            Some(byte) => {
                output[count] = byte;
                count += 1;
                if byte == b'\n' || byte == b'\r' {
                    break;
                }
            }
            None => break,
        }
    }
    Ok(count)
}

fn pl011_write(input: &[u8]) -> Result<usize, i64> {
    let uart = uart::Uart;
    for &byte in input {
        uart.write_byte(byte);
    }
    Ok(input.len())
}

/// Register the built-in QEMU PL011 serial console.
pub fn init() -> Result<DeviceId, i64> {
    let id = register(
        "pl011-uart0",
        CLASS_SERIAL,
        FLAG_CONSOLE | FLAG_READABLE | FLAG_WRITABLE,
        DeviceOps {
            read: Some(pl011_read),
            write: Some(pl011_write),
            read_blocks: None,
            write_blocks: None,
        },
    )?;
    Ok(id)
}

/// Validate the registered console metadata and dispatch path without
/// consuming user input or writing test bytes to the console.
pub fn self_test(id: DeviceId) -> bool {
    match get_info(id) {
        Some(info) => {
            info.name == "pl011-uart0"
                && info.class == CLASS_SERIAL
                && (info.flags & (FLAG_CONSOLE | FLAG_READABLE | FLAG_WRITABLE))
                    == (FLAG_CONSOLE | FLAG_READABLE | FLAG_WRITABLE)
                && find_by_name("pl011-uart0").map(|found| found.id) == Some(id)
                && device_read(id, &mut []) == Ok(0)
                && device_write(id, &[]) == Ok(0)
                && device_read(u32::MAX, &mut []) == Err(-19)
        }
        None => false,
    }
}
