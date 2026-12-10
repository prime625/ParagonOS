//! Polling VirtIO-MMIO v2 block driver for QEMU's AArch64 `virt` machine.
//! Uses one split virtqueue and 512-byte sector operations. DMA buffers and
//! queue structures are identity-mapped kernel memory; interrupts are not used.

use core::hint::spin_loop;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};
use super::{DeviceOps, DeviceId, CLASS_BLOCK, FLAG_READABLE, FLAG_WRITABLE};

const MMIO_BASE: usize = 0x0A00_0000;
const MMIO_STRIDE: usize = 0x200;
const MMIO_SLOTS: usize = 32;
const MAGIC: u32 = 0x7472_6976;
const DEVICE_BLOCK: u32 = 2;
const SECTOR_SIZE: usize = 512;
const QUEUE_SIZE: usize = 8;
const STATUS_ACK: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;
const STATUS_FEATURES_OK: u32 = 8;
const DESC_NEXT: u16 = 1;
const DESC_WRITE: u16 = 2;
const REQUEST_READ: u32 = 0;
const REQUEST_WRITE: u32 = 1;

const REG_MAGIC: usize = 0x000;
const REG_VERSION: usize = 0x004;
const REG_DEVICE_ID: usize = 0x008;
const REG_DEVICE_FEATURES: usize = 0x010;
const REG_DEVICE_FEATURES_SEL: usize = 0x014;
const REG_DRIVER_FEATURES: usize = 0x020;
const REG_DRIVER_FEATURES_SEL: usize = 0x024;
const REG_QUEUE_SEL: usize = 0x030;
const REG_QUEUE_NUM_MAX: usize = 0x034;
const REG_QUEUE_NUM: usize = 0x038;
const REG_QUEUE_READY: usize = 0x044;
const REG_QUEUE_NOTIFY: usize = 0x050;
const REG_STATUS: usize = 0x070;
const REG_QUEUE_DESC_LOW: usize = 0x080;
const REG_QUEUE_DESC_HIGH: usize = 0x084;
const REG_QUEUE_AVAIL_LOW: usize = 0x090;
const REG_QUEUE_AVAIL_HIGH: usize = 0x094;
const REG_QUEUE_USED_LOW: usize = 0x0A0;
const REG_QUEUE_USED_HIGH: usize = 0x0A4;
const REG_CONFIG: usize = 0x100;

#[repr(C)]
#[derive(Clone, Copy)]
struct Descriptor { addr: u64, len: u32, flags: u16, next: u16 }
impl Descriptor { const EMPTY: Self = Self { addr: 0, len: 0, flags: 0, next: 0 }; }
#[repr(C)]
struct Available { flags: u16, idx: u16, ring: [u16; QUEUE_SIZE], used_event: u16 }
#[repr(C)]
#[derive(Clone, Copy)]
struct UsedElement { id: u32, len: u32 }
#[repr(C)]
struct Used { flags: u16, idx: u16, ring: [UsedElement; QUEUE_SIZE], avail_event: u16 }
#[repr(C)]
struct RequestHeader { request_type: u32, reserved: u32, sector: u64 }

#[repr(align(4096))]
struct DescPage([Descriptor; QUEUE_SIZE]);
#[repr(align(4096))]
struct AvailPage(Available);
#[repr(align(4096))]
struct UsedPage(Used);
#[repr(align(16))]
struct SectorBuffer([u8; SECTOR_SIZE]);

static mut QUEUE_DESC: DescPage = DescPage([Descriptor::EMPTY; QUEUE_SIZE]);
static mut QUEUE_AVAIL: AvailPage = AvailPage(Available { flags: 0, idx: 0, ring: [0; QUEUE_SIZE], used_event: 0 });
static mut QUEUE_USED: UsedPage = UsedPage(Used { flags: 0, idx: 0, ring: [UsedElement { id: 0, len: 0 }; QUEUE_SIZE], avail_event: 0 });
static mut HEADER: RequestHeader = RequestHeader { request_type: 0, reserved: 0, sector: 0 };
static mut STATUS: u8 = 0xFF;
static mut BUFFER: SectorBuffer = SectorBuffer([0; SECTOR_SIZE]);
static LOCK: AtomicBool = AtomicBool::new(false);
static mut BASE: usize = 0;
static mut CAPACITY_SECTORS: u64 = 0;
static mut DEVICE_ID: DeviceId = 0;
static mut LAST_USED: u16 = 0;

#[inline] unsafe fn mmio_read(base: usize, offset: usize) -> u32 { read_volatile((base + offset) as *const u32) }
#[inline] unsafe fn mmio_write(base: usize, offset: usize, value: u32) { write_volatile((base + offset) as *mut u32, value); }
#[inline] fn dma_barrier() { unsafe { core::arch::asm!("dmb osh", options(nostack, preserves_flags)); } }

fn probe() -> Option<usize> {
    for slot in 0..MMIO_SLOTS {
        let base = MMIO_BASE + slot * MMIO_STRIDE;
        unsafe {
            if mmio_read(base, REG_MAGIC) == MAGIC
                && mmio_read(base, REG_VERSION) == 2
                && mmio_read(base, REG_DEVICE_ID) == DEVICE_BLOCK {
                return Some(base);
            }
        }
    }
    None
}

fn set_status(base: usize, status: u32) { unsafe { mmio_write(base, REG_STATUS, status); } }

fn configure(base: usize) -> Result<u64, i64> {
    unsafe {
        set_status(base, STATUS_ACK);
        set_status(base, STATUS_ACK | STATUS_DRIVER);
        mmio_write(base, REG_DEVICE_FEATURES_SEL, 1);
        let high = mmio_read(base, REG_DEVICE_FEATURES);
        if (high & 1) == 0 { set_status(base, 0x80); return Err(-19); } // VERSION_1 required
        mmio_write(base, REG_DRIVER_FEATURES_SEL, 0);
        mmio_write(base, REG_DRIVER_FEATURES, 0);
        mmio_write(base, REG_DRIVER_FEATURES_SEL, 1);
        mmio_write(base, REG_DRIVER_FEATURES, 1);
        set_status(base, STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK);
        if (mmio_read(base, REG_STATUS) & STATUS_FEATURES_OK) == 0 {
            set_status(base, 0x80); return Err(-5);
        }

        mmio_write(base, REG_QUEUE_SEL, 0);
        let max = mmio_read(base, REG_QUEUE_NUM_MAX) as usize;
        if max < QUEUE_SIZE { set_status(base, 0x80); return Err(-28); }
        mmio_write(base, REG_QUEUE_NUM, QUEUE_SIZE as u32);

        let desc = core::ptr::addr_of!(QUEUE_DESC) as u64;
        let avail = core::ptr::addr_of!(QUEUE_AVAIL) as u64;
        let used = core::ptr::addr_of!(QUEUE_USED) as u64;
        mmio_write(base, REG_QUEUE_DESC_LOW, desc as u32);
        mmio_write(base, REG_QUEUE_DESC_HIGH, (desc >> 32) as u32);
        mmio_write(base, REG_QUEUE_AVAIL_LOW, avail as u32);
        mmio_write(base, REG_QUEUE_AVAIL_HIGH, (avail >> 32) as u32);
        mmio_write(base, REG_QUEUE_USED_LOW, used as u32);
        mmio_write(base, REG_QUEUE_USED_HIGH, (used >> 32) as u32);
        mmio_write(base, REG_QUEUE_READY, 1);

        let capacity = read_volatile((base + REG_CONFIG) as *const u64);
        if capacity == 0 { set_status(base, 0x80); return Err(-5); }
        set_status(base, STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK);
        Ok(capacity)
    }
}

fn submit_locked(sector: u64, write: bool) -> Result<(), i64> {
    let result = unsafe {
        let base = BASE;
        if base == 0 || sector >= CAPACITY_SECTORS { Err(-22) } else {
            HEADER.request_type = if write { REQUEST_WRITE } else { REQUEST_READ };
            HEADER.reserved = 0;
            HEADER.sector = sector;
            STATUS = 0xFF;
            let header_addr = core::ptr::addr_of!(HEADER) as u64;
            let buffer_addr = core::ptr::addr_of!(BUFFER) as u64;
            let status_addr = core::ptr::addr_of!(STATUS) as u64;
            let desc_ptr = core::ptr::addr_of_mut!(QUEUE_DESC.0) as *mut Descriptor;
            write_volatile(desc_ptr.add(0), Descriptor { addr: header_addr, len: 16, flags: DESC_NEXT, next: 1 });
            write_volatile(desc_ptr.add(1), Descriptor { addr: buffer_addr, len: SECTOR_SIZE as u32, flags: DESC_NEXT | if write { 0 } else { DESC_WRITE }, next: 2 });
            write_volatile(desc_ptr.add(2), Descriptor { addr: status_addr, len: 1, flags: DESC_WRITE, next: 0 });

            let avail = core::ptr::addr_of_mut!(QUEUE_AVAIL.0);
            let idx = read_volatile(core::ptr::addr_of!((*avail).idx));
            write_volatile(core::ptr::addr_of_mut!((*avail).ring[(idx as usize) % QUEUE_SIZE]), 0);
            dma_barrier();
            write_volatile(core::ptr::addr_of_mut!((*avail).idx), idx.wrapping_add(1));
            dma_barrier();
            mmio_write(base, REG_QUEUE_NOTIFY, 0);

            let used = core::ptr::addr_of!(QUEUE_USED.0);
            let mut spins = 0usize;
            while read_volatile(core::ptr::addr_of!((*used).idx)) == LAST_USED && spins < 50_000_000 {
                spin_loop(); spins += 1;
            }
            if spins == 50_000_000 { Err(-110) } else {
                dma_barrier();
                LAST_USED = LAST_USED.wrapping_add(1);
                if read_volatile(core::ptr::addr_of!(STATUS)) == 0 { Ok(()) } else { Err(-5) }
            }
        }
    };
    result
}

fn acquire() {
    while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        spin_loop();
    }
}
fn release() { LOCK.store(false, Ordering::Release); }

fn read_sector(sector: u64, output: &mut [u8; SECTOR_SIZE]) -> Result<(), i64> {
    acquire();
    let result = submit_locked(sector, false);
    if result.is_ok() {
        unsafe { output.copy_from_slice(&BUFFER.0); }
    }
    release();
    result
}
fn write_sector(sector: u64, input: &[u8; SECTOR_SIZE]) -> Result<(), i64> {
    acquire();
    unsafe { BUFFER.0.copy_from_slice(input); }
    let result = submit_locked(sector, true);
    release();
    result
}
fn block_read(first: u64, output: &mut [u8]) -> Result<usize, i64> {
    if output.len() % SECTOR_SIZE != 0 { return Err(-22); }
    for (index, chunk) in output.chunks_exact_mut(SECTOR_SIZE).enumerate() {
        let mut sector_data = [0u8; SECTOR_SIZE];
        read_sector(first.checked_add(index as u64).ok_or(-22)?, &mut sector_data)?;
        chunk.copy_from_slice(&sector_data);
    }
    Ok(output.len())
}
fn block_write(first: u64, input: &[u8]) -> Result<usize, i64> {
    if input.len() % SECTOR_SIZE != 0 { return Err(-22); }
    for (index, chunk) in input.chunks_exact(SECTOR_SIZE).enumerate() {
        let mut sector_data = [0u8; SECTOR_SIZE];
        sector_data.copy_from_slice(chunk);
        write_sector(first.checked_add(index as u64).ok_or(-22)?, &sector_data)?;
    }
    Ok(input.len())
}

/// Probe and register the first VirtIO-MMIO block device.
pub fn init() -> Result<DeviceId, i64> {
    let base = probe().ok_or(-19)?;
    let capacity = configure(base)?;
    unsafe { BASE = base; CAPACITY_SECTORS = capacity; }
    let id = super::register(
        "virtio-blk0", CLASS_BLOCK, FLAG_READABLE | FLAG_WRITABLE,
        DeviceOps { read: None, write: None, read_blocks: Some(block_read), write_blocks: Some(block_write) },
    )?;
    unsafe { DEVICE_ID = id; }
    Ok(id)
}

pub fn device_id() -> DeviceId { unsafe { DEVICE_ID } }
pub fn capacity_sectors() -> u64 { unsafe { CAPACITY_SECTORS } }

/// The first boot writes a known marker; subsequent boots verify that the same
/// marker is still on the disk, proving that the QEMU disk image is persistent.
pub fn persistence_self_test() -> Result<bool, i64> {
    const TEST_SECTOR: u64 = 7;
    const MARKER: &[u8; 16] = b"PARAGONOS-DISK01";
    let mut sector = [0u8; SECTOR_SIZE];
    let id = device_id();
    super::device_read_blocks(id, TEST_SECTOR, &mut sector)?;
    if &sector[..MARKER.len()] == MARKER { return Ok(true); }
    sector.fill(0);
    sector[..MARKER.len()].copy_from_slice(MARKER);
    super::device_write_blocks(id, TEST_SECTOR, &sector)?;
    let mut verify = [0u8; SECTOR_SIZE];
    super::device_read_blocks(id, TEST_SECTOR, &mut verify)?;
    if &verify[..MARKER.len()] == MARKER { Ok(false) } else { Err(-5) }
}
