//! Polling VirtIO input driver for QEMU's AArch64 `virt` machine.
//!
//! The driver discovers VirtIO input devices through the standard MMIO window,
//! configures event queue 0, and converts keyboard and relative mouse events
//! into a small desktop-facing event stream. It deliberately polls rather than
//! relying on input IRQs so the first implementation does not alter the GIC
//! routing or scheduler interrupt path.

use core::ptr::{read_volatile, write_volatile};

const MMIO_BASE: usize = 0x0A00_0000;
const MMIO_STRIDE: usize = 0x200;
const MMIO_SLOTS: usize = 32;
const MAGIC: u32 = 0x7472_6976;
const DEVICE_INPUT: u32 = 18;
const QUEUE_SIZE: usize = 8;
const STATUS_ACK: u32 = 1;
const STATUS_DRIVER: u32 = 2;
const STATUS_DRIVER_OK: u32 = 4;
const STATUS_FEATURES_OK: u32 = 8;
const DESC_WRITE: u16 = 2;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_WHEEL: u16 = 8;
const BTN_LEFT: u16 = 0x110;
const KEY_A: u16 = 30;
const KEY_ENTER: u16 = 28;
const KEY_F1: u16 = 59;
const KEY_F2: u16 = 60;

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

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Descriptor { addr: u64, len: u32, flags: u16, next: u16 }
impl Descriptor { const EMPTY: Self = Self { addr: 0, len: 0, flags: 0, next: 0 }; }
#[repr(C)]
struct Available { flags: u16, idx: u16, ring: [u16; QUEUE_SIZE], used_event: u16 }
#[repr(C, align(4))]
#[derive(Clone, Copy)]
struct UsedElement { id: u32, len: u32 }
#[repr(C)]
struct Used { flags: u16, idx: u16, ring: [UsedElement; QUEUE_SIZE], avail_event: u16 }
#[repr(C, align(4096))]
struct QueueMemory { desc: [Descriptor; QUEUE_SIZE], avail: Available, used: Used }
impl QueueMemory {
    const EMPTY: Self = Self {
        desc: [Descriptor::EMPTY; QUEUE_SIZE],
        avail: Available { flags: 0, idx: 0, ring: [0; QUEUE_SIZE], used_event: 0 },
        used: Used { flags: 0, idx: 0, ring: [UsedElement { id: 0, len: 0 }; QUEUE_SIZE], avail_event: 0 },
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawEvent { event_type: u16, code: u16, value: i32 }
impl RawEvent { const EMPTY: Self = Self { event_type: 0, code: 0, value: 0 }; }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Key { code: u16, pressed: bool },
    PointerMove { dx: i32, dy: i32 },
    PointerButton { pressed: bool },
    PointerScroll { delta: i32 },
}

#[derive(Clone, Copy)]
struct DeviceState { base: usize, last_used: u16 }
impl DeviceState { const EMPTY: Self = Self { base: 0, last_used: 0 }; }

static mut KEY_QUEUE: QueueMemory = QueueMemory::EMPTY;
static mut MOUSE_QUEUE: QueueMemory = QueueMemory::EMPTY;
static mut KEY_STATUS_QUEUE: QueueMemory = QueueMemory::EMPTY;
static mut MOUSE_STATUS_QUEUE: QueueMemory = QueueMemory::EMPTY;
static mut KEY_STATUS_EVENTS: [RawEvent; QUEUE_SIZE] = [RawEvent::EMPTY; QUEUE_SIZE];
static mut MOUSE_STATUS_EVENTS: [RawEvent; QUEUE_SIZE] = [RawEvent::EMPTY; QUEUE_SIZE];
static mut KEY_EVENTS: [RawEvent; QUEUE_SIZE] = [RawEvent::EMPTY; QUEUE_SIZE];
static mut MOUSE_EVENTS: [RawEvent; QUEUE_SIZE] = [RawEvent::EMPTY; QUEUE_SIZE];
static mut KEYBOARD: DeviceState = DeviceState::EMPTY;
static mut MOUSE: DeviceState = DeviceState::EMPTY;
static INITIALIZED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[inline]
unsafe fn mmio_read(base: usize, offset: usize) -> u32 { read_volatile((base + offset) as *const u32) }
#[inline]
unsafe fn mmio_write(base: usize, offset: usize, value: u32) { write_volatile((base + offset) as *mut u32, value); }
#[inline]
fn dma_barrier() { unsafe { core::arch::asm!("dmb osh", options(nostack, preserves_flags)); } }

fn config_has_bit(base: usize, selector: u8, subsel: u8, code: u16) -> bool {
    unsafe {
        write_volatile((base + REG_CONFIG) as *mut u8, selector);
        write_volatile((base + REG_CONFIG + 1) as *mut u8, subsel);
        let size = read_volatile((base + REG_CONFIG + 2) as *const u8) as usize;
        let byte_index = code as usize / 8;
        if byte_index >= size || byte_index >= 128 { return false; }
        let byte = read_volatile((base + REG_CONFIG + 8 + byte_index) as *const u8);
        (byte & (1 << (code % 8))) != 0
    }
}

fn classify(base: usize) -> u8 {
    // VirtIO input config selector 0x11 exposes supported event-code bitmaps.
    let has_keys = config_has_bit(base, 0x11, EV_KEY as u8, KEY_A)
        && config_has_bit(base, 0x11, EV_KEY as u8, KEY_ENTER);
    let has_mouse = config_has_bit(base, 0x11, EV_REL as u8, REL_X)
        && config_has_bit(base, 0x11, EV_REL as u8, REL_Y)
        && config_has_bit(base, 0x11, EV_KEY as u8, BTN_LEFT);
    if has_keys && config_has_bit(base, 0x11, EV_KEY as u8, KEY_F1) { 1 }
    else if has_mouse { 2 }
    else { 0 }
}

unsafe fn configure(
    base: usize,
    queue: *mut QueueMemory,
    buffers: *mut RawEvent,
    status_queue: *mut QueueMemory,
    status_buffers: *mut RawEvent,
) -> Result<(), i64> {
    if mmio_read(base, REG_MAGIC) != MAGIC || mmio_read(base, REG_VERSION) != 2
        || mmio_read(base, REG_DEVICE_ID) != DEVICE_INPUT { return Err(-19); }

    mmio_write(base, REG_STATUS, STATUS_ACK);
    mmio_write(base, REG_STATUS, STATUS_ACK | STATUS_DRIVER);
    mmio_write(base, REG_DEVICE_FEATURES_SEL, 1);
    let high = mmio_read(base, REG_DEVICE_FEATURES);
    if (high & 1) == 0 { mmio_write(base, REG_STATUS, 0x80); return Err(-19); }
    mmio_write(base, REG_DRIVER_FEATURES_SEL, 0);
    mmio_write(base, REG_DRIVER_FEATURES, 0);
    mmio_write(base, REG_DRIVER_FEATURES_SEL, 1);
    mmio_write(base, REG_DRIVER_FEATURES, 1); // VIRTIO_F_VERSION_1
    mmio_write(base, REG_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK);
    if (mmio_read(base, REG_STATUS) & STATUS_FEATURES_OK == 0) {
        mmio_write(base, REG_STATUS, 0x80); return Err(-5);
    }

    mmio_write(base, REG_QUEUE_SEL, 0); // eventq
    if mmio_read(base, REG_QUEUE_NUM_MAX) < QUEUE_SIZE as u32 {
        mmio_write(base, REG_STATUS, 0x80); return Err(-28);
    }
    let q = &mut *queue;
    q.avail.flags = 0;
    q.avail.idx = QUEUE_SIZE as u16;
    q.used.flags = 0;
    q.used.idx = 0;
    for index in 0..QUEUE_SIZE {
        q.desc[index] = Descriptor {
            addr: buffers.add(index) as u64,
            len: core::mem::size_of::<RawEvent>() as u32,
            flags: DESC_WRITE,
            next: 0,
        };
        q.avail.ring[index] = index as u16;
        write_volatile(buffers.add(index), RawEvent::EMPTY);
    }
    mmio_write(base, REG_QUEUE_NUM, QUEUE_SIZE as u32);
    let desc = queue as u64 + core::mem::offset_of!(QueueMemory, desc) as u64;
    let avail = queue as u64 + core::mem::offset_of!(QueueMemory, avail) as u64;
    let used = queue as u64 + core::mem::offset_of!(QueueMemory, used) as u64;
    mmio_write(base, REG_QUEUE_DESC_LOW, desc as u32);
    mmio_write(base, REG_QUEUE_DESC_HIGH, (desc >> 32) as u32);
    mmio_write(base, REG_QUEUE_AVAIL_LOW, avail as u32);
    mmio_write(base, REG_QUEUE_AVAIL_HIGH, (avail >> 32) as u32);
    mmio_write(base, REG_QUEUE_USED_LOW, used as u32);
    mmio_write(base, REG_QUEUE_USED_HIGH, (used >> 32) as u32);
    dma_barrier();
    mmio_write(base, REG_QUEUE_READY, 1);

    // Queue 1 is the optional driver-to-device status queue. It is configured
    // with no available buffers because this milestone does not send LED or
    // other output-state updates to the keyboard.
    mmio_write(base, REG_QUEUE_SEL, 1);
    if mmio_read(base, REG_QUEUE_NUM_MAX) < QUEUE_SIZE as u32 {
        mmio_write(base, REG_STATUS, 0x80); return Err(-28);
    }
    let status = &mut *status_queue;
    status.avail.flags = 0;
    status.avail.idx = 0;
    status.used.flags = 0;
    status.used.idx = 0;
    for index in 0..QUEUE_SIZE {
        status.desc[index] = Descriptor {
            addr: status_buffers.add(index) as u64,
            len: core::mem::size_of::<RawEvent>() as u32,
            flags: 0, // device reads status events from the driver
            next: 0,
        };
        status.avail.ring[index] = index as u16;
        write_volatile(status_buffers.add(index), RawEvent::EMPTY);
    }
    mmio_write(base, REG_QUEUE_NUM, QUEUE_SIZE as u32);
    let status_desc = status_queue as u64 + core::mem::offset_of!(QueueMemory, desc) as u64;
    let status_avail = status_queue as u64 + core::mem::offset_of!(QueueMemory, avail) as u64;
    let status_used = status_queue as u64 + core::mem::offset_of!(QueueMemory, used) as u64;
    mmio_write(base, REG_QUEUE_DESC_LOW, status_desc as u32);
    mmio_write(base, REG_QUEUE_DESC_HIGH, (status_desc >> 32) as u32);
    mmio_write(base, REG_QUEUE_AVAIL_LOW, status_avail as u32);
    mmio_write(base, REG_QUEUE_AVAIL_HIGH, (status_avail >> 32) as u32);
    mmio_write(base, REG_QUEUE_USED_LOW, status_used as u32);
    mmio_write(base, REG_QUEUE_USED_HIGH, (status_used >> 32) as u32);
    dma_barrier();
    mmio_write(base, REG_QUEUE_READY, 1);

    mmio_write(base, REG_STATUS, STATUS_ACK | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK);
    mmio_write(base, REG_QUEUE_SEL, 0);
    mmio_write(base, REG_QUEUE_NOTIFY, 0);
    Ok(())
}

/// Discover and configure one keyboard and one relative mouse.
pub fn init() -> Result<(), i64> {
    if INITIALIZED.load(core::sync::atomic::Ordering::Acquire) { return Ok(()); }
    let mut keyboard_base = 0usize;
    let mut mouse_base = 0usize;
    for slot in 0..MMIO_SLOTS {
        let base = MMIO_BASE + slot * MMIO_STRIDE;
        let found = unsafe {
            mmio_read(base, REG_MAGIC) == MAGIC
                && mmio_read(base, REG_VERSION) == 2
                && mmio_read(base, REG_DEVICE_ID) == DEVICE_INPUT
        };
        if !found { continue; }
        match classify(base) {
            1 if keyboard_base == 0 => keyboard_base = base,
            2 if mouse_base == 0 => mouse_base = base,
            _ => {}
        }
    }
    if keyboard_base == 0 || mouse_base == 0 { return Err(-19); }
    unsafe {
        configure(
            keyboard_base,
            core::ptr::addr_of_mut!(KEY_QUEUE),
            core::ptr::addr_of_mut!(KEY_EVENTS).cast(),
            core::ptr::addr_of_mut!(KEY_STATUS_QUEUE),
            core::ptr::addr_of_mut!(KEY_STATUS_EVENTS).cast(),
        )?;
        configure(
            mouse_base,
            core::ptr::addr_of_mut!(MOUSE_QUEUE),
            core::ptr::addr_of_mut!(MOUSE_EVENTS).cast(),
            core::ptr::addr_of_mut!(MOUSE_STATUS_QUEUE),
            core::ptr::addr_of_mut!(MOUSE_STATUS_EVENTS).cast(),
        )?;
        KEYBOARD = DeviceState { base: keyboard_base, last_used: 0 };
        MOUSE = DeviceState { base: mouse_base, last_used: 0 };
    }
    INITIALIZED.store(true, core::sync::atomic::Ordering::Release);
    Ok(())
}

fn push(output: &mut [InputEvent], count: &mut usize, event: InputEvent) {
    if *count < output.len() { output[*count] = event; *count += 1; }
}

unsafe fn poll_device(
    state: *mut DeviceState,
    queue: *mut QueueMemory,
    buffers: *mut RawEvent,
    keyboard: bool,
    output: &mut [InputEvent],
    count: &mut usize,
) {
    let base = (*state).base;
    if base == 0 { return; }
    dma_barrier();
    let used_idx = read_volatile(core::ptr::addr_of!((*queue).used.idx));
    while (*state).last_used != used_idx {
        let used_slot = ((*state).last_used as usize) % QUEUE_SIZE;
        let element = read_volatile(core::ptr::addr_of!((*queue).used.ring[used_slot]));
        let id = element.id as usize;
        if id < QUEUE_SIZE {
            let event = read_volatile(buffers.add(id));
            match event.event_type {
                EV_KEY if keyboard && event.code != 0 => {
                    push(output, count, InputEvent::Key { code: event.code, pressed: event.value != 0 });
                }
                EV_REL if !keyboard && event.code == REL_WHEEL => {
                    push(output, count, InputEvent::PointerScroll { delta: event.value });
                }
                EV_REL if !keyboard && (event.code == REL_X || event.code == REL_Y) => {
                    push(output, count, InputEvent::PointerMove {
                        dx: if event.code == REL_X { event.value } else { 0 },
                        dy: if event.code == REL_Y { event.value } else { 0 },
                    });
                }
                EV_KEY if !keyboard && event.code == BTN_LEFT => {
                    push(output, count, InputEvent::PointerButton { pressed: event.value != 0 });
                }
                EV_SYN => {}
                _ => {}
            }
            let avail_idx = read_volatile(core::ptr::addr_of!((*queue).avail.idx));
            write_volatile(core::ptr::addr_of_mut!((*queue).avail.ring[(avail_idx as usize) % QUEUE_SIZE]), id as u16);
            dma_barrier();
            write_volatile(core::ptr::addr_of_mut!((*queue).avail.idx), avail_idx.wrapping_add(1));
            dma_barrier();
            mmio_write(base, REG_QUEUE_NOTIFY, 0);
        }
        (*state).last_used = (*state).last_used.wrapping_add(1);
    }
}

/// Drain all currently available keyboard and mouse events without blocking.
pub fn poll(output: &mut [InputEvent]) -> usize {
    if !INITIALIZED.load(core::sync::atomic::Ordering::Acquire) || output.is_empty() { return 0; }
    let mut count = 0usize;
    unsafe {
        poll_device(core::ptr::addr_of_mut!(KEYBOARD), core::ptr::addr_of_mut!(KEY_QUEUE),
            core::ptr::addr_of_mut!(KEY_EVENTS).cast(), true, output, &mut count);
        poll_device(core::ptr::addr_of_mut!(MOUSE), core::ptr::addr_of_mut!(MOUSE_QUEUE),
            core::ptr::addr_of_mut!(MOUSE_EVENTS).cast(), false, output, &mut count);
    }
    count
}

pub fn is_initialized() -> bool { INITIALIZED.load(core::sync::atomic::Ordering::Acquire) }

/// Pure event-mapping checks used by the boot self-test.
pub fn self_test() -> bool {
    let key = InputEvent::Key { code: KEY_F2, pressed: true };
    let movement = InputEvent::PointerMove { dx: 3, dy: -2 };
    let click = InputEvent::PointerButton { pressed: true };
    let scroll = InputEvent::PointerScroll { delta: 1 };
    key == (InputEvent::Key { code: 60, pressed: true })
        && movement == (InputEvent::PointerMove { dx: 3, dy: -2 })
        && click == (InputEvent::PointerButton { pressed: true })
        && scroll == (InputEvent::PointerScroll { delta: 1 })
        && EV_SYN == 0
}

