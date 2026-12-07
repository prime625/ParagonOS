//! Minimal AArch64 EL0 system-call boundary for ParagonOS 0.0.8.
//!
//! ABI: x8 = syscall number, x0 = argument/result, SVC #0.
//! This proves EL0 entry, SVC dispatch, and controlled return to EL1.
//! The coarse identity map is still shared with EL0; memory isolation is not
//! implemented and this must not be treated as a security boundary.

use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};
use crate::scheduler::InterruptContext;

const SYS_PING: u64 = 0;
const SYS_EXIT: u64 = 1;
const PING_RESULT: u64 = 0x5041_5241;

#[repr(align(16))]
struct UserStack([u8; 4096]);
static mut USER_STACK: UserStack = UserStack([0; 4096]);

#[no_mangle]
pub static mut USER_RETURN_SP: u64 = 0;
#[no_mangle]
pub static mut USER_RETURN_LR: u64 = 0;

static USER_TEST_OK: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn enter_user_mode(entry: usize, user_stack_top: usize);
    fn user_test_entry() -> !;
    fn user_return_trampoline() -> !;
}

pub fn run_user_test() -> bool {
    USER_TEST_OK.store(false, Ordering::Release);
    let stack_top = unsafe {
        let stack = addr_of_mut!(USER_STACK.0) as *mut u8;
        stack.add(4096) as usize
    };
    unsafe { enter_user_mode(user_test_entry as usize, stack_top); }
    USER_TEST_OK.load(Ordering::Acquire)
}

#[no_mangle]
pub extern "C" fn sync_handler(context: *mut InterruptContext) -> *mut InterruptContext {
    if context.is_null() {
        crate::exception_handler(8);
    }

    let esr: u64;
    unsafe {
        core::arch::asm!("mrs {0}, ESR_EL1", out(reg) esr, options(nomem, nostack, preserves_flags));
    }
    let exception_class = (esr >> 26) & 0x3F;
    let immediate = esr & 0xFFFF;
    if exception_class != 0x15 || immediate != 0 {
        crate::exception_handler(8);
    }

    unsafe {
        let frame = &mut *context;
        match frame.x[8] {
            SYS_PING => frame.x[0] = PING_RESULT,
            SYS_EXIT => {
                USER_TEST_OK.store(frame.x[0] == 1, Ordering::Release);
                frame.elr = user_return_trampoline as usize as u64;
                frame.spsr = 0x3C5; // EL1h with D/A/I/F masked.
            }
            _ => frame.x[0] = (-38i64) as u64, // -ENOSYS
        }
    }
    context
}
