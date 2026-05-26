#![no_std]
#![no_main]

use redoubt_userlib::sys;

#[no_mangle]
fn main() -> ! {
    sys::debug_write(b"console: server up\n");
    sys::exit(0);
}
