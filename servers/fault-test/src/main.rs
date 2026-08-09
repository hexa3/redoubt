#![no_std]
#![no_main]

// uses the shared user runtime, including its panic handler and `_start`.
use redoubt_userlib as _;

// just for testing. #UD is a fault from ring 3 that
// redoubt survives, the kernel should kill this task and give 0x106 to its parent.
#[no_mangle]
fn main() -> ! {
    unsafe { core::arch::asm!("int3", options(noreturn)) }
}
