#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::msg;
use redoubt_userlib::{sys, CapSlot};

static HELLO_ELF: &[u8] = include_bytes!(env!("REDOUBT_ELF_HELLO"));
static FAULT_TEST_ELF: &[u8] = include_bytes!(env!("REDOUBT_ELF_FAULT_TEST"));

// initfs: first userspace program, starts everything else

#[no_mangle]
fn main() -> ! {
    let x = CapSlot(0); // console
    let _ = x.call(msg::pack(b"initfs: userspace alive\n"));
    let thing = HELLO_ELF.len();
    let mut tmp2: alloc::vec::Vec<u8> = b"initfs: hello is ".to_vec();
    push_num(&mut tmp2, thing as u64);
    tmp2.extend_from_slice(b" bytes\n");
    let _ = x.call(msg::pack(&tmp2));
    // a write only copy (no grant) should not be able to give hello a cap
    let w_only = x.derive(redoubt_userlib::R_WRITE).unwrap();
    match redoubt_userlib::spawn(HELLO_ELF, &[(w_only, redoubt_userlib::R_WRITE)]) {
        Ok(_) => {
            let _ = x.call(msg::pack(b"initfs: BUG non-grant cap worked\n"));
        }
        Err(_) => {
            let _ = x.call(msg::pack(b"initfs: non-grant spawn denied\n"));
        }
    }
    match redoubt_userlib::spawn(HELLO_ELF, &[(x, redoubt_userlib::R_WRITE)]) {
        Ok(t) => {
            let mut s: alloc::vec::Vec<u8> = b"initfs: started hello tid ".to_vec();
            push_num(&mut s, t);
            s.push(b'\n');
            let _ = x.call(msg::pack(&s));
            if let Ok((_, code)) = redoubt_userlib::wait_for(t) {
                let mut s: alloc::vec::Vec<u8> = b"initfs: hello exited ".to_vec();
                push_num(&mut s, code);
                s.push(b'\n');
                let _ = x.call(msg::pack(&s));
            }
        }
        Err(e) => {
            let mut s: alloc::vec::Vec<u8> = b"initfs: spawn failed ".to_vec();
            push_num(&mut s, e);
            s.push(b'\n');
            let _ = x.call(msg::pack(&s));
        }
    }
    // fault-test crashes on purpose, kernel should give us 0x106
    if let Ok(t) = redoubt_userlib::spawn(FAULT_TEST_ELF, &[]) {
        if let Ok((_, code)) = redoubt_userlib::wait_for(t) {
            let mut s: alloc::vec::Vec<u8> = b"initfs: fault-test exited ".to_vec();
            push_num(&mut s, code);
            s.push(b'\n');
            let _ = x.call(msg::pack(&s));
        }
    }
    loop {
        let _ = redoubt_userlib::sleep(1000);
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
