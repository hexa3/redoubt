#![no_std]
#![no_main]

use redoubt_userlib as _;

#[no_mangle]
fn main() -> ! {
    unsafe {
        core::arch::asm!("int 0x80", in("rax") 42u64, in("rdi") 1u64, in("rsi") 2u64, in("rdx") 3u64);
    }
    loop {}
}
