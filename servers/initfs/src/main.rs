#![no_std]
#![no_main]

extern crate alloc;

use redoubt_crypto::ed25519;
use redoubt_userlib::{sys, CapSlot};

// initfs: first userspace program, starts everything else
// the programs inside are listed in a manifest that gets signed at build
// time, we check the signature before running anything.

static MANIFEST: &[u8] = include_bytes!(env!("REDOUBT_STORE_MANIFEST"));
static SIG: &[u8] = include_bytes!(env!("REDOUBT_STORE_SIG"));
static PUB_HEX: &str = env!("REDOUBT_STORE_PUB");

static HELLO_ELF: &[u8] = include_bytes!(env!("REDOUBT_ELF_HELLO"));
static FAULT_TEST_ELF: &[u8] = include_bytes!(env!("REDOUBT_ELF_FAULT_TEST"));

fn say(s: &[u8]) {
    sys::debug_write(s);
}

fn say_num(prefix: &[u8], v: u64, suffix: &[u8]) {
    let mut line = alloc::vec::Vec::with_capacity(prefix.len() + 22 + suffix.len());
    line.extend_from_slice(prefix);
    push_num(&mut line, v);
    line.extend_from_slice(suffix);
    say(&line);
}

fn pinned_pubkey() -> [u8; ed25519::PUBLIC_LEN] {
    let mut k = [0u8; 32];
    for i in 0..32 {
        k[i] = u8::from_str_radix(PUB_HEX.get(i * 2..i * 2 + 2).unwrap_or("zz"), 16).unwrap_or(0);
    }
    k
}

#[no_mangle]
fn main() -> ! {
    say(b"initfs: userspace alive\n");

    let mut sig = [0u8; 64];
    if SIG.len() == 64 {
        sig.copy_from_slice(SIG);
    } else {
        say(b"initfs: FATAL manifest signature malformed\n");
        sys::exit(9);
    }
    match ed25519::verify(&pinned_pubkey(), MANIFEST, &sig) {
        Ok(()) => say(b"initfs: program store signature VERIFIED\n"),
        Err(_) => {
            say(b"initfs: FATAL program store FAILED SIGNATURE - refusing\n");
            sys::exit(9);
        }
    }

    let console = CapSlot(0);

    // giving away a cap without the grant right has to fail
    let w_only = match console.derive(redoubt_userlib::R_WRITE) {
        Ok(slot) => slot,
        Err(e) => {
            say_num(b"initfs: derive failed errno ", e, b"\n");
            sys::exit(4);
        }
    };
    match redoubt_userlib::spawn(HELLO_ELF, &[(w_only, redoubt_userlib::R_WRITE)]) {
        Ok(_) => {
            say(b"initfs: BUG: delegation via non-grant cap succeeded!\n");
            sys::exit(3);
        }
        Err(e) => say_num(
            b"initfs: spawn via non-grant cap DENIED as expected (errno ",
            e,
            b")\n",
        ),
    }

    for elf in [HELLO_ELF, FAULT_TEST_ELF] {
        match redoubt_userlib::spawn(elf, &[(console, redoubt_userlib::R_WRITE)]) {
            Ok(t) => match redoubt_userlib::wait_for(t) {
                Ok((_, code)) => say_num(b"initfs: child exited ", code, b"\n"),
                Err(e) => say_num(b"initfs: wait failed errno ", e, b"\n"),
            },
            Err(e) => say_num(b"initfs: spawn failed errno ", e, b"\n"),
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
