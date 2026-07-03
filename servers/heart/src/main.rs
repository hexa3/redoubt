#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::{sys, CapSlot};

// heart: prints a heartbeat every 2 seconds.

#[no_mangle]
fn main() -> ! {
    redoubt_userlib::set_name("heart");
    let console = CapSlot(0);

    loop {
        let line: alloc::vec::Vec<u8> = b"[heart] beat\n".to_vec();
        if !redoubt_userlib::print_split(console, &line) {
            sys::exit(9); // console lost
        }
        if redoubt_userlib::sleep(200).is_err() {
            sys::exit(10);
        }
    }
}

fn push_num(out: &mut alloc::vec::Vec<u8>, mut v: u64) {
    if v == 0 {
        out.push(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut n = 0;
    while v > 0 {
        buf[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    while n > 0 {
        n -= 1;
        out.push(buf[n]);
    }
}
