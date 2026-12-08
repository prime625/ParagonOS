//! AArch64 EL1 physical timer and QEMU virt GICv2 interrupt support.
//!
//! This implementation targets QEMU `virt` using its GICv2-compatible
//! distributor and CPU interface. The ARM physical timer is PPI interrupt 30.
//! It is not yet a portable interrupt-controller abstraction for real boards.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU64, Ordering};

const GICD_BASE: usize = 0x0800_0000;
const GICC_BASE: usize = 0x0801_0000;
const GICD_CTLR: usize = GICD_BASE;
const GICD_ISENABLER0: usize = GICD_BASE + 0x100;
const GICC_CTLR: usize = GICC_BASE;
const GICC_PMR: usize = GICC_BASE + 0x04;
const GICC_IAR: usize = GICC_BASE + 0x0C;
const GICC_EOIR: usize = GICC_BASE + 0x10;

const PHYSICAL_TIMER_IRQ: u32 = 30;
const TICKS_PER_SECOND: u64 = 1_000;

static TIMER_FREQUENCY: AtomicU64 = AtomicU64::new(0);
static TIMER_INTERVAL: AtomicU64 = AtomicU64::new(0);
static TICK_COUNT: AtomicU64 = AtomicU64::new(0);
static LAST_INTERRUPT_ID: AtomicU64 = AtomicU64::new(u64::MAX);

#[inline]
unsafe fn mmio_read(address: usize) -> u32 {
    read_volatile(address as *const u32)
}

#[inline]
unsafe fn mmio_write(address: usize, value: u32) {
    write_volatile(address as *mut u32, value);
}

/// Configure the QEMU virt GICv2 distributor and CPU interface.
/// Call while IRQ exceptions are masked.
pub fn init_controller() -> bool {
    unsafe {
        // Disable both interfaces while configuring them.
        mmio_write(GICC_CTLR, 0);
        mmio_write(GICD_CTLR, 0);

        // Set the CPU priority mask to accept all interrupt priorities.
        mmio_write(GICC_PMR, 0xFF);

        // Enable the physical timer PPI (interrupt ID 30).
        mmio_write(GICD_ISENABLER0, 1u32 << PHYSICAL_TIMER_IRQ);

        // Enable distributor and CPU interface.
        mmio_write(GICD_CTLR, 1);
        mmio_write(GICC_CTLR, 1);
        core::arch::asm!("dsb sy", "isb", options(nostack, preserves_flags));

        (mmio_read(GICD_CTLR) & 1) != 0 && (mmio_read(GICC_CTLR) & 1) != 0
    }
}

/// Configure and start the EL1 physical timer at 100 Hz while keeping IRQs masked.
/// The scheduler's first context restore unmasks IRQs only after a task stack is active.
pub fn start_masked() -> bool {
    let frequency: u64;
    unsafe {
        core::arch::asm!("mrs {0}, CNTFRQ_EL0", out(reg) frequency, options(nomem, nostack, preserves_flags));
    }
    if frequency == 0 {
        return false;
    }

    let interval = (frequency / TICKS_PER_SECOND).max(1);
    TIMER_FREQUENCY.store(frequency, Ordering::Release);
    TIMER_INTERVAL.store(interval, Ordering::Release);
    TICK_COUNT.store(0, Ordering::Release);

    unsafe {
        // Disable, set the first deadline, then enable the physical timer.
        core::arch::asm!(
            "msr CNTP_CTL_EL0, xzr",
            "msr CNTP_TVAL_EL0, {interval}",
            "msr CNTP_CTL_EL0, {enable}",
            "isb",
            interval = in(reg) interval,
            enable = in(reg) 1u64,
            options(nostack, preserves_flags)
        );
        core::arch::asm!("dsb sy", "isb", options(nostack, preserves_flags));
    }
    true
}

/// Start the timer and immediately unmask IRQs. Kept for simple non-scheduler tests.
pub fn start() -> bool {
    if !start_masked() {
        return false;
    }
    enable_irqs();
    true
}

/// Unmask IRQ exceptions while leaving FIQ and SError masked.
pub fn enable_irqs() {
    unsafe {
        core::arch::asm!("msr daifclr, #2", options(nomem, nostack, preserves_flags));
    }
}

/// Stop the physical timer and mask IRQ exceptions again.
pub fn stop() {
    unsafe {
        core::arch::asm!(
            "msr daifset, #2",
            "msr CNTP_CTL_EL0, xzr",
            "isb",
            options(nostack, preserves_flags)
        );
    }
}

/// Current number of physical timer interrupts received.
pub fn ticks() -> u64 {
    TICK_COUNT.load(Ordering::Acquire)
}

/// Last interrupt ID acknowledged from the GIC, for early IRQ diagnostics.
pub fn last_interrupt_id() -> u64 {
    LAST_INTERRUPT_ID.load(Ordering::Acquire)
}

/// Called from the assembly IRQ entry after it saves the interrupted context.
/// Acknowledges and completes the GIC interrupt. Returns true for timer IRQs.
pub fn handle_irq() -> bool {
    unsafe {
        let interrupt_id = mmio_read(GICC_IAR) & 0x3FF;
        LAST_INTERRUPT_ID.store(interrupt_id as u64, Ordering::Release);
        if interrupt_id == 1023 {
            return false; // GIC spurious interrupt; no EOI is required.
        }

        let is_timer = interrupt_id == PHYSICAL_TIMER_IRQ;
        if is_timer {
            let interval = TIMER_INTERVAL.load(Ordering::Acquire);
            if interval != 0 {
                core::arch::asm!(
                    "msr CNTP_TVAL_EL0, {interval}",
                    "isb",
                    interval = in(reg) interval,
                    options(nostack, preserves_flags)
                );
            }
            TICK_COUNT.fetch_add(1, Ordering::AcqRel);
        }

        // Complete this interrupt at the GIC CPU interface.
        mmio_write(GICC_EOIR, interrupt_id);
        core::arch::asm!("dsb sy", options(nostack, preserves_flags));
        is_timer
    }
}
