#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};

mod memory;

core::arch::global_asm!(include_str!("boot.s"));
core::arch::global_asm!(include_str!("vectors.s"));

const PL011_UART_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_UART_BASE;
const UART_FR: usize = PL011_UART_BASE + 0x18;
const UART_FR_TXFF: u32 = 1 << 5;

struct Uart;

impl Uart {
    fn write_byte(&self, byte: u8) {
        unsafe {
            while (read_volatile(UART_FR as *const u32) & UART_FR_TXFF) != 0 {}
            write_volatile(UART_DR as *mut u32, byte as u32);
        }
    }

    fn write_str(&self, text: &str) {
        for byte in text.bytes() {
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
    }

    fn write_hex(&self, value: u64) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.write_str("0x");
        for shift in (0..16).rev() {
            self.write_byte(HEX[((value >> (shift * 4)) & 0xF) as usize]);
        }
    }
}

fn read_cpu_registers() -> (u64, u64, u64) {
    let current_el: u64;
    let midr: u64;
    let mpidr: u64;
    unsafe {
        core::arch::asm!("mrs {0}, CurrentEL", out(reg) current_el, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, MIDR_EL1", out(reg) midr, options(nomem, nostack, preserves_flags));
        core::arch::asm!("mrs {0}, MPIDR_EL1", out(reg) mpidr, options(nomem, nostack, preserves_flags));
    }
    (current_el, midr, mpidr)
}

extern "C" {
    static __kernel_end: u8;
    static exception_vectors: u8;
}

/// Called by the assembly entry point after the stack and BSS are initialized.
#[no_mangle]
pub extern "C" fn kernel_main() -> ! {
    let uart = Uart;

    uart.write_str("\n================================\n");
    uart.write_str("          PARAGONOS\n");
    uart.write_str("================================\n");
    uart.write_str("Architecture: AArch64\n");
    uart.write_str("Kernel: ParagonOS microkernel foundation\n");
    uart.write_str("Version: 0.0.2\n");
    uart.write_str("--------------------------------\n");
    uart.write_str("[ OK ] ARM64 entry point reached\n");
    uart.write_str("[ OK ] Stack and BSS initialized\n");
    uart.write_str("[ OK ] PL011 UART responding\n");

    let (current_el, midr, mpidr) = read_cpu_registers();
    uart.write_str("[ OK ] CPU information read\n");
    uart.write_str("CurrentEL: ");
    uart.write_hex(current_el);
    uart.write_str("\nMIDR_EL1: ");
    uart.write_hex(midr);
    uart.write_str("\nMPIDR_EL1: ");
    uart.write_hex(mpidr);
    uart.write_str("\n");

    unsafe {
        let vectors = core::ptr::addr_of!(exception_vectors) as usize;
        core::arch::asm!(
            "msr VBAR_EL1, {base}",
            "isb",
            base = in(reg) vectors,
            options(nostack, preserves_flags)
        );
    }
    uart.write_str("[ OK ] Exception vectors installed\n");

    let kernel_end = unsafe { &__kernel_end as *const u8 as usize };
    memory::init(kernel_end, 0x6000_0000);
    uart.write_str("[ OK ] Bootstrap physical memory allocator ready\n");

    match memory::allocate_frame() {
        Some(frame) => {
            uart.write_str("[ OK ] Allocated bootstrap frame at ");
            uart.write_hex(frame as u64);
            uart.write_str("\n");
        }
        None => uart.write_str("[FAIL] No bootstrap memory available\n"),
    }

    uart.write_str("\nPARAGONOS KERNEL INITIALIZED\n");
    uart.write_str("System is running.\n");

    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}

/// All vectors currently enter this fatal reporter. Context save/restore and
/// returning from recoverable exceptions will be implemented in a later milestone.
#[no_mangle]
pub extern "C" fn exception_handler(vector: u64) -> ! {
    let uart = Uart;
    uart.write_str("\n[ EXCEPTION ] AArch64 vector index: ");
    uart.write_hex(vector);
    uart.write_str("\nKernel halted.\n");
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    let uart = Uart;
    uart.write_str("\n[ PANIC ] ParagonOS kernel panic\n");
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack, preserves_flags));
        }
    }
}
