#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::sys;

#[no_mangle]
fn main() -> ! {
    let mut text = alloc::vec::Vec::new();
    text.extend_from_slice(b"console: server up");
    text.push(b'\n');
    for _ in 0..3 {
        sys::debug_write(&text);
        sys::yield_now();
    }
    sys::exit(0);
}
