#![no_std]
#![no_main]

extern crate alloc;

use core::mem;
use redoubt_userlib::msg;
use redoubt_userlib::{sys, CapSlot};

// console: prints what other tasks send it (slot 0) and gives typed
// lines to whoever asks with "read" on stdin (slot 1)

// messages starting with SOH get printed as is (no [tid] prefix)
const SOH: u8 = 0x01;

#[derive(Default)]
struct Editor {
    line: alloc::vec::Vec<u8>,
    /// lines typed before anyone asked for them
    ready: alloc::vec::Vec<alloc::vec::Vec<u8>>,
}

impl Editor {
    /// feed one byte, echoes as it goes. returns Some(line) when
    /// this byte ended a line.
    fn feed(&mut self, b: u8) -> Option<alloc::vec::Vec<u8>> {
        // todo: tab completion
        match b {
            0x08 => {
                if self.line.pop().is_some() {
                    sys::debug_write_raw(b"\x08 \x08");
                }
                None
            }
            b'\n' | b'\r' => {
                sys::debug_write_raw(b"\n");
                let done = mem::replace(&mut self.line, alloc::vec::Vec::new());
                if done.is_empty() {
                    None // enter on an empty line, nothing to give
                } else {
                    Some(done)
                }
            }
            0x20..=0x7e => {
                self.line.push(b);
                sys::debug_write_raw(&[b]);
                None
            }
            _ => None, // other control bytes aren't text
        }
    }
}

#[no_mangle]
fn main() -> ! {
    redoubt_userlib::set_name("console");
    sys::debug_write(b"console: server up\n");
    let out = CapSlot(0);
    let stdin = CapSlot(1);
    let mut ed = Editor::default();
    let mut kbuf = [0u8; 16];
    let mut read_open = false;

    loop {
        // ---- input side: take a reader or finish one ----
        if !read_open {
            match stdin.recv_until(redoubt_userlib::ticks() + 20) {
                Ok((_tid, words)) => {
                    let text = msg::unpack(&words);
                    if text.as_slice() == b"read" {
                        read_open = true;
                        if let Some(line) = pop_ready(&mut ed.ready) {
                            stdin.reply(msg::pack(&line));
                            read_open = false;
                        }
                    } else {
                        // someone used the input channel wrong
                        stdin.reply(msg::pack(b"err: stdin?"));
                    }
                }
                Err(10) => {} // nothing happened this round
                Err(e) => sys::exit(e),
            }
        }

        // ---- output side ----
        match out.recv_until(redoubt_userlib::ticks() + 10) {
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
            Err(10) => {}
            Err(e) => sys::exit(e),
        }

        // ---- keyboard ----
        loop {
            match redoubt_userlib::input_try_read(&mut kbuf) {
                Ok(0) => break,
                Ok(n) => {
                    for &b in &kbuf[..n] {
                        if let Some(done) = ed.feed(b) {
                            ed.ready.push(done);
                        }
                    }
                }
                Err(_) => break,
            }
        }

        // ---- give a waiting reader the oldest finished line ----
        if read_open {
            if let Some(line) = pop_ready(&mut ed.ready) {
                stdin.reply(msg::pack(&line));
                read_open = false;
            }
        }
    }
}

fn pop_ready(ready: &mut alloc::vec::Vec<alloc::vec::Vec<u8>>) -> Option<alloc::vec::Vec<u8>> {
    if ready.is_empty() {
        None
    } else {
        Some(ready.remove(0))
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
