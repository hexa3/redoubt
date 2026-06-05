#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::sys;

#[no_mangle]
fn main() -> ! {
    redoubt_userlib::set_name("console");
    let mut text = alloc::vec::Vec::new();
    text.extend_from_slice(b"console: server up");
    text.push(b'\n');
    sys::debug_write(&text);
    sys::exit(0);
}
