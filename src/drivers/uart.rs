//! PL011 UART driver for the QEMU `virt` machine.

use core::ptr::{read_volatile, write_volatile};

const PL011_UART_BASE: usize = 0x0900_0000;
const UART_DR: usize = PL011_UART_BASE;
const UART_FR: usize = PL011_UART_BASE + 0x18;
const UART_FR_TXFF: u32 = 1 << 5;
const UART_FR_RXFE: u32 = 1 << 4;

pub struct Uart;

impl Uart {
    /// Return one received byte without waiting. `None` means the PL011 RX FIFO
    /// is empty; callers can remain preemptible while polling from EL0.
    pub fn read_byte_nonblocking(&self) -> Option<u8> {
        unsafe {
            if (read_volatile(UART_FR as *const u32) & UART_FR_RXFE) != 0 {
                None
            } else {
                Some((read_volatile(UART_DR as *const u32) & 0xFF) as u8)
            }
        }
    }

    pub fn write_byte(&self, byte: u8) {
        unsafe {
            while (read_volatile(UART_FR as *const u32) & UART_FR_TXFF) != 0 {}
            write_volatile(UART_DR as *mut u32, byte as u32);
        }
    }

    pub fn write_str(&self, text: &str) {
        for byte in text.bytes() {
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
    }

    pub fn write_hex(&self, value: u64) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.write_str("0x");
        for shift in (0..16).rev() {
            self.write_byte(HEX[((value >> (shift * 4)) & 0xF) as usize]);
        }
    }

    pub fn write_dec(&self, mut value: usize) {
        if value == 0 {
            self.write_byte(b'0');
            return;
        }

        let mut digits = [0u8; 20];
        let mut count = 0usize;
        while value > 0 && count < digits.len() {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
        while count > 0 {
            count -= 1;
            self.write_byte(digits[count]);
        }
    }
}
