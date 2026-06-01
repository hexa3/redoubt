#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::sys;

#[no_mangle]
fn main() -> ! {
    let mut text = alloc::vec::Vec::new();
    text.extend_from_slice(b"console: server up");
    text.push(b'\n');
    sys::debug_write(&text);
    unsafe { core::arch::asm!("ud2") };
    sys::exit(0);
}
