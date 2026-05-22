#![no_std]
#![no_main]

use redoubt_userlib as _;

// first user program! doesn't do anything yet
#[no_mangle]
fn main() -> ! {
    loop {}
}
