#![no_std]
#![no_main]

extern crate alloc;

use redoubt_userlib::msg;
use redoubt_userlib::{sys, CapSlot};

// supd: starts the services listed in the signed roster (from storaged)
// and keeps track of them.
//
// caps from initfs: slot 0 console, slot 1 initfs (fetch), slot 2 query,
// slot 3 config, slot 4 sup endpoint (served here)

const MAX_SERVICES: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SvcState {
    Stopped,
    Running(u64), // tid
    Waiting(u64), // tick to resume at
    Failed,
}

struct Service {
    name: alloc::string::String,
    autostart: bool,
    restart: bool,
    state: SvcState,
    failures: u32,
    restarts: u64,
}

#[no_mangle]
fn main() -> ! {
    redoubt_userlib::set_name("supd");
    let console = CapSlot(0);
    let fs = CapSlot(1);
    let query = CapSlot(2);
    let config = CapSlot(3);
    let sup = CapSlot(4);

    say(console, b"[supd] starting\n");

    let mut services: alloc::vec::Vec<Service> = alloc::vec::Vec::new();
    load_roster(query, &mut services);

    // todo: start order is just the roster order, services can't depend on each other
    for i in 0..services.len() {
        if services[i].autostart {
            spawn_service(i, &mut services, console, fs, query);
        }
    }

    supervise(services, console, fs, query, config, sup)
}

fn say(console: CapSlot, s: &[u8]) {
    let _ = redoubt_userlib::print_split(console, s);
}

fn push_num(out: &mut alloc::vec::Vec<u8>, mut v: u64) {
    if v == 0 {
        out.push(b'0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut n = 0;
    while v > 0 {
        buf[n] = b'0' + (v % 10) as u64 as u8;
        v /= 10;
        n += 1;
    }
    while n > 0 {
        n -= 1;
        out.push(buf[n]);
    }
}

/// get the signed roster from storaged. calls wait until storaged
/// listens. the order garantees it got spawned before us.
fn load_roster(query: CapSlot, out: &mut alloc::vec::Vec<Service>) {
    let count = match query.call(msg::pack(b"roster-count")) {
        Ok(w) => core::str::from_utf8(&msg::unpack(&w))
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(0),
        Err(_) => 0,
    };
    for i in 0..count {
        let mut req: alloc::vec::Vec<u8> = b"roster ".to_vec();
        push_num(&mut req, i as u64);
        if let Ok(w) = query.call(msg::pack(&req)) {
            let line = msg::unpack(&w);
            let parts: alloc::vec::Vec<&[u8]> = line
                .split(|&b| b == b' ')
                .filter(|p| !p.is_empty())
                .collect();
            if parts.len() >= 3 {
                out.push(Service {
                    name: alloc::string::String::from(
                        core::str::from_utf8(parts[0]).unwrap_or("?"),
                    ),
                    autostart: parts[1] == b"autostart",
                    restart: parts[2] == b"restart",
                    state: SvcState::Stopped,
                    failures: 0,
                    restarts: 0,
                });
            }
        }
    }
}

/// get program bytes from initfs's checked store. initfs refuses any program that's
/// not in its manifest that got checked at boot.

fn strip_prefix<'a>(s: &'a [u8], p: &[u8]) -> Option<&'a [u8]> {
    if s.len() >= p.len() && &s[..p.len()] == p {
        Some(&s[p.len()..])
    } else {
        None
    }
}

fn trim(mut s: &[u8]) -> &[u8] {
    while let Some(&f) = s.first() {
        if f == b' ' || f == b'\t' {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&l) = s.last() {
        if l == b' ' || l == b'\t' {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn fetch_program(fs: CapSlot, name: &[u8]) -> Result<alloc::vec::Vec<u8>, u64> {
    let mut req: alloc::vec::Vec<u8> = b"fetch ".to_vec();
    req.extend_from_slice(name);
    let reply = fs.call(msg::pack(&req))?;
    let text = msg::unpack(&reply);
    let raw_len: &str = match strip_prefix(&text, b"len ") {
        Some(r) => match core::str::from_utf8(r) {
            Ok(s) => s,
            Err(_) => return Err(17),
        },
        None => return Err(17),
    };
    let len: usize = match raw_len.trim().parse() {
        Ok(v) => v,
        Err(_) => return Err(17),
    };

    let mut buf: alloc::vec::Vec<u8> = alloc::vec::Vec::with_capacity(len);
    while buf.len() < len {
        let mut creq: alloc::vec::Vec<u8> = b"chunk ".to_vec();
        creq.extend_from_slice(name);
        creq.push(b' ');
        push_num(&mut creq, buf.len() as u64);
        let words = fs.call(msg::pack(&creq))?;
        let want = len - buf.len();
        let take = want.min(38);
        let mut tmp = [0u8; 40];
        redoubt_userlib::raw::unpack_all(&words, &mut tmp);
        buf.extend_from_slice(&tmp[..take]);
    }
    Ok(buf)
}

fn spawn_service(
    idx: usize,
    services: &mut alloc::vec::Vec<Service>,
    console: CapSlot,
    fs: CapSlot,
    query: CapSlot,
) -> bool {
    let name = services[idx].name.as_bytes().to_vec();
    let elf = match fetch_program(fs, &name) {
        Ok(e) => e,
        Err(_) => return false,
    };
    // spawn masks only ever shrink: children get our
    // console (write only, can't pass it on) and the query endpoint
    // (call only). no deriving first, a W only copy would lose its
    // grant bit and couldn't be passed on.
    match redoubt_userlib::spawn(
        &elf,
        &[
            (CapSlot(0), redoubt_userlib::R_WRITE),
            (CapSlot(2), redoubt_userlib::R_WRITE),
        ],
    ) {
        Ok(tid) => {
            services[idx].state = SvcState::Running(tid);
            services[idx].failures = 0;
            let _ = query;
            true
        }
        Err(_) => {
            services[idx].state = SvcState::Failed;
            false
        }
    }
}

/// answer commands
fn supervise(
    mut services: alloc::vec::Vec<Service>,
    console: CapSlot,
    fs: CapSlot,
    query: CapSlot,
    config: CapSlot,
    sup: CapSlot,
) -> ! {
    loop {
        match sup.recv() {
            Ok((_, words)) => {
                let req = msg::unpack(&words);
                let reply = handle_op(&mut services, console, fs, query, config, &req);
                sup.reply(msg::pack(&reply));
            }
            Err(e) => sys::exit(e),
        }
    }
}

fn handle_op(
    services: &mut alloc::vec::Vec<Service>,
    console: CapSlot,
    fs: CapSlot,
    query: CapSlot,
    config: CapSlot,
    req: &[u8],
) -> alloc::vec::Vec<u8> {
    let _ = (console, fs, query, config);
    if req == b"status-count" {
        let mut v: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
        push_num(&mut v, services.len() as u64);
        return v;
    }
    if let Some(rest) = strip_prefix(req, b"status ") {
        let idx: usize = core::str::from_utf8(trim(rest))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(usize::MAX);
        if let Some(s) = services.get(idx) {
            let mut v: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
            v.extend_from_slice(s.name.as_bytes());
            v.push(b' ');
            match s.state {
                SvcState::Running(_) => v.extend_from_slice(b"running"),
                SvcState::Stopped => v.extend_from_slice(b"stopped"),
                SvcState::Waiting(_) => v.extend_from_slice(b"backoff"),
                SvcState::Failed => v.extend_from_slice(b"FAILED"),
            }
            return v;
        }
        return b"err: range".to_vec();
    }
    b"err: op?".to_vec()
}

