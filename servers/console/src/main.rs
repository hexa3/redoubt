#![no_std]
#![no_main]

use redoubt_userlib as _;

#[no_mangle]
fn main() -> ! {
    // does the kernel see this?
    unsafe { core::arch::asm!("int3") };
    loop {}
}
