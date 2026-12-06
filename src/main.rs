#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};

// Include the AArch64 entry point in the final kernel image.
core::arch::global_asm!(include_str!("boot.s"));

const PL011_UART_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_UART_BASE;
const UART_FR: usize = PL011_UART_BASE + 0x18;
const UART_FR_TXFF: u32 = 1 << 5;

/// Minimal polling UART output for the QEMU `virt` machine.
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
}

#[no_mangle]
pub extern "C" fn kernel_main() -> ! {
    let uart = Uart;

    uart.write_str("\n================================\n");
    uart.write_str("          PARAGONOS\n");
    uart.write_str("================================\n");
    uart.write_str("Architecture: AArch64\n");
    uart.write_str("Kernel: ParagonOS first-boot kernel\n");
    uart.write_str("Version: 0.0.1\n");
    uart.write_str("--------------------------------\n");
    uart.write_str("[ OK ] ARM64 entry point reached\n");
    uart.write_str("[ OK ] Stack initialized\n");
    uart.write_str("[ OK ] PL011 UART responding\n");
    uart.write_str("\nPARAGONOS KERNEL INITIALIZED\n");
    uart.write_str("System is running.\n");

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