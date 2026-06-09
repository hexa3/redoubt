#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::sys;

#[no_mangle]
fn main() -> ! {
    for i in 1..=3u64 {
        let mut text = alloc::vec::Vec::new();
        text.extend_from_slice(b"hello from task #");
        push_num(&mut text, i);
        text.push(b'\n');
        redoubt_userlib::send(redoubt_userlib::msg::pack(&text));
    }
    sys::exit(7);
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
