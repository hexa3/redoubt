#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::msg;
use redoubt_userlib::{sys, CapSlot};

// messages starting with SOH get printed as is (no [tid] prefix)
const SOH: u8 = 0x01;

#[no_mangle]
fn main() -> ! {
    redoubt_userlib::set_name("console");
    sys::debug_write(b"console: server up\n");
    let out = CapSlot(0);
    loop {
        match out.recv() {
            Ok((tid, words)) => {
                let text = msg::unpack(&words);
                let prefixed: alloc::vec::Vec<u8> = match text.first() {
                    Some(&SOH) => text[1..].to_vec(),
                    _ => {
                        let mut line: alloc::vec::Vec<u8> = b"[tid ".to_vec();
                        push_num(&mut line, tid);
                        line.extend_from_slice(b"] ");
                        line.extend_from_slice(&text);
                        line
                    }
                };
                sys::debug_write_raw(&prefixed);
                out.reply([1, 0, 0, 0, 0]);
            }
            Err(e) => sys::exit(e),
        }
    }
}

fn push_num(out: &mut alloc::vec::Vec<u8>, mut v: u64) {
    if v == 0 {
        out.push(b'0');
        return;
    }
    let mut digits = [0u8; 20];
    let mut n = 0;
    while v > 0 {
        digits[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    while n > 0 {
        n -= 1;
        out.push(digits[n]);
    }
}
