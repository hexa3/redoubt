#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::msg;
use redoubt_userlib::{sys, CapSlot};

// shell: reads lines from the console and runs commands

const SOH: u8 = 0x01;

struct Console {
    out: CapSlot,
    stdin: CapSlot,
}

impl Console {
    /// print as is (no [tid] prefix), in chunks if it's longer than a message
    fn print(&self, s: &[u8]) -> bool {
        redoubt_userlib::print_split(self.out, s)
    }

    /// line reads use their own stdin endpoint.
    fn read_line(&self) -> alloc::vec::Vec<u8> {
        match self.stdin.call(msg::pack(b"read")) {
            Ok(words) => msg::unpack(&words),
            Err(_) => alloc::vec::Vec::new(),
        }
    }
}

#[no_mangle]
fn main() -> ! {
    let console = Console {
        out: CapSlot(0),
        stdin: CapSlot(1),
    };
    console.print(b"redoubt shell ready. type 'help'.\n");
    loop {
        console.print(b"> ");
        let line = console.read_line();
        let text = trim(&line);
        if text.is_empty() {
            continue;
        }
        if !execute(&console, text) {
            sys::exit(8); // console lost
        }
    }
}

/// only false if the console endpoint broke
fn execute(console: &Console, line: &[u8]) -> bool {
    let (cmd, rest) = split_cmd(line);
    match cmd {
        b"help" => help(console),
        b"echo" => {
            let mut out = alloc::vec::Vec::with_capacity(rest.len() + 1);
            out.extend_from_slice(rest);
            out.push(b'\n');
            console.print(&out)
        }
        b"uptime" => {
            let mut out: alloc::vec::Vec<u8> = b"up ".to_vec();
            push_num(&mut out, redoubt_userlib::ticks() / 100);
            out.extend_from_slice(b" s\n");
            console.print(&out)
        }
        b"stats" => match redoubt_userlib::stats() {
            Ok(st) => {
                let mut l1: alloc::vec::Vec<u8> = b"frames used/total: ".to_vec();
                push_num(&mut l1, st.frames_used);
                l1.push(b'/');
                push_num(&mut l1, st.frames_total);
                l1.push(b'\n');
                console.print(&l1)
            }
            Err(_) => console.print(b"stats unavailable\n"),
        },
        b"reboot" => {
            redoubt_userlib::reboot()
        }
        _ => {
            let mut out: alloc::vec::Vec<u8> = b"unknown command: ".to_vec();
            out.extend_from_slice(line);
            out.push(b'\n');
            console.print(&out)
        }
    }
}

fn help(console: &Console) -> bool {
    console.print(b"commands: help, echo <text>, uptime, stats, reboot\n")
}

fn split_cmd(line: &[u8]) -> (&[u8], &[u8]) {
    match line.iter().position(|&c| c == b' ') {
        Some(i) => (&line[..i], trim(&line[i..])),
        None => (line, b""),
    }
}

fn trim(mut s: &[u8]) -> &[u8] {
    while let Some(&f) = s.first() {
        if f == b' ' {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&l) = s.last() {
        if l == b' ' {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn push_num(out: &mut alloc::vec::Vec<u8>, v: u64) {
    let mut v = v;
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
