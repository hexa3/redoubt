#![no_std]
#![no_main]

extern crate alloc;

use redoubt_crypto::hmac;
use redoubt_crypto::layout;
use redoubt_userlib::msg;
use redoubt_userlib::{sys, CapSlot};

// storaged: keeps the system config on the disk.
//
// caps from initfs: slot 0 console, slot 1 query endpoint, slot 2 config
// endpoint, slot 3 the disk (block cap, only if there is a disk)

/// built in factory defaults: what recovery mode serves, exactly
/// what `redoubt-tools mkvol` signs as generation 1.
pub const FACTORY_PAYLOAD: &[u8] =
    b"# redoubt system definition v1\ndevice-id=redoubt-dev-01\nmin-generation=1\nservice heart autostart restart\n";
const FACTORY_CONFIG: &[u8] = b"hostname=redoubt-dev-01\n";

struct RosterEntry {
    name: alloc::string::String,
    autostart: bool,
    restart: bool,
}

#[no_mangle]
fn main() -> ! {
    redoubt_userlib::set_name("storaged");
    let console = CapSlot(0);
    let query = CapSlot(1);
    let config = CapSlot(2);
    // slot 3 only exists if the kernel found a volume disk
    let block = probe_block_cap();

    say(console, b"[storaged] starting\n");

    let mut st = State {
        recovery: true,
        block,
        vol_key: [0u8; 32],
        active: None,
        generation: 0,
        payload: FACTORY_PAYLOAD.to_vec(),
        overrides: FACTORY_CONFIG.to_vec(),
        cfg_gen: 0,
        roster: parse_roster(FACTORY_PAYLOAD),
        device_id: find_kv(FACTORY_PAYLOAD, b"device-id")
            .unwrap_or(b"redoubt-device")
            .to_vec(),
    };

    match block {
        Some(cap) => mount(&mut st, cap, console),
        None => say(console, b"[storaged] no block capability: RECOVERY mode\n"),
    }

    serve(st, console, query, config, block)
}

struct State {
    recovery: bool,
    block: Option<CapSlot>,
    vol_key: [u8; 32],
    active: Option<layout::SlotId>,
    generation: u64,
    payload: alloc::vec::Vec<u8>,
    overrides: alloc::vec::Vec<u8>,
    cfg_gen: u64,
    roster: alloc::vec::Vec<RosterEntry>,
    device_id: alloc::vec::Vec<u8>,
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
        buf[n] = b'0' + (v % 10) as u8;
        v /= 10;
        n += 1;
    }
    while n > 0 {
        n -= 1;
        out.push(buf[n]);
    }
}

/// slot 3 has the whole disk cap if there is one. check cheaply
fn probe_block_cap() -> Option<CapSlot> {
    // block derives are narrowed, ask for a real (not empty) range
    match CapSlot(3).derive_block(redoubt_userlib::R_READ, 0, 1) {
        Ok(_) => Some(CapSlot(3)),
        Err(_) => None,
    }
}

fn parse_roster(payload: &[u8]) -> alloc::vec::Vec<RosterEntry> {
    let mut out = alloc::vec::Vec::new();
    for line in payload.split(|&b| b == b'\n') {
        let line = trim(line);
        if let Some(rest) = strip_prefix(line, b"service ") {
            let parts: alloc::vec::Vec<&[u8]> = rest
                .split(|&b| b == b' ')
                .filter(|p| !p.is_empty())
                .collect();
            if parts.len() >= 3 {
                out.push(RosterEntry {
                    name: alloc::string::String::from(
                        core::str::from_utf8(parts[0]).unwrap_or("?"),
                    ),
                    autostart: parts[1] == b"autostart",
                    restart: parts[2] == b"restart",
                });
            }
        }
    }
    out
}

fn find_kv<'a>(payload: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    for line in payload.split(|&b| b == b'\n') {
        let line = trim(line);
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        if let Some(eq) = line.iter().position(|&c| c == b'=') {
            if &line[..eq] == key {
                return Some(trim(&line[eq + 1..]));
            }
        }
    }
    None
}

fn lookup(st: &State, key: &[u8]) -> Option<alloc::vec::Vec<u8>> {
    // runtime overrides win over the signed defaults
    for line in st.overrides.split(|&b| b == b'\n') {
        let line = trim(line);
        if let Some(eq) = line.iter().position(|&c| c == b'=') {
            if &line[..eq] == key {
                return Some(trim(&line[eq + 1..]).to_vec());
            }
        }
    }
    find_kv(&st.payload, key).map(|v| v.to_vec())
}

fn trim(mut s: &[u8]) -> &[u8] {
    while let Some(&f) = s.first() {
        if f == b' ' || f == b'\t' || f == b'\r' {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&l) = s.last() {
        if l == b' ' || l == b'\t' || l == b'\r' {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn strip_prefix<'a>(s: &'a [u8], p: &[u8]) -> Option<&'a [u8]> {
    if s.len() >= p.len() && &s[..p.len()] == p {
        Some(&s[p.len()..])
    } else {
        None
    }
}

fn br(cap: CapSlot, lba: u64, sectors: u16, buf: &mut [u8]) -> bool {
    redoubt_userlib::block_read(cap, lba, sectors, buf).is_ok()
}

fn bw(cap: CapSlot, lba: u64, sectors: u16, buf: &[u8]) -> bool {
    redoubt_userlib::block_write(cap, lba, sectors, buf).is_ok()
}

fn mount(st: &mut State, cap: CapSlot, console: CapSlot) {
    let mut sec = [0u8; layout::SECTOR];

    if !br(cap, layout::SUPERBLOCK_LBA, 1, &mut sec) {
        say(console, b"[storaged] disk read failed: RECOVERY mode\n");
        return;
    }
    if &sec[0..8] != layout::SB_MAGIC {
        say(console, b"[storaged] volume unformatted: RECOVERY mode\n");
        return;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&sec[layout::SB_KEY_OFF..layout::SB_KEY_OFF + 32]);
    if !layout::superblock_valid(&key, &sec) {
        say(console, b"[storaged] superblock corrupt: RECOVERY mode\n");
        return;
    }
    let Some((active, gen_a, gen_b)) = layout::parse_superblock(&sec) else {
        return;
    };
    st.vol_key = key;
    st.active = active;
    st.generation = if active == Some(layout::SlotId::B) {
        gen_b
    } else {
        gen_a
    };
    st.recovery = false;

    // ---- runtime config overrides ----
    if br(cap, layout::CONFIG_LBA, 1, &mut sec) && &sec[0..8] == layout::CFG_MAGIC {
        let expect_mac = hmac::HmacSha256::oneshot(&st.vol_key, &sec[..448]);
        let mut got = [0u8; 32];
        got.copy_from_slice(&sec[448..480]);
        if layout::constant_time_eq(&expect_mac, &got) {
            if let Some((_mac, gen, text)) = layout::parse_config(&sec) {
                st.overrides.clear();
                st.overrides.extend_from_slice(text);
                st.cfg_gen = gen;
            }
        } else {
            say(
                console,
                b"[storaged] config blob corrupt: defaults in effect\n",
            );
        }
    }

    let mut banner: alloc::vec::Vec<u8> = b"[storaged] mounted gen ".to_vec();
    push_num(&mut banner, st.generation);
    banner.push(b'\n');
    say(console, &banner);
}

fn serve(
    mut st: State,
    console: CapSlot,
    query: CapSlot,
    _config: CapSlot,
    _block_unused: Option<CapSlot>,
) -> ! {
    loop {
        let (_, words) = match query.recv() {
            Ok(r) => r,
            Err(e) => sys::exit(e),
        };
        let req = msg::unpack(&words);
        let reply = handle_query(&mut st, console, &req);
        query.reply(msg::pack(&reply));
    }
}

fn handle_query(st: &mut State, console: CapSlot, req: &[u8]) -> alloc::vec::Vec<u8> {
    if req == b"slot" {
        let mut v = b"slot ".to_vec();
        v.push(match st.active {
            Some(layout::SlotId::A) => b'A',
            Some(layout::SlotId::B) => b'B',
            None => b'-',
        });
        v.extend_from_slice(b" gen ");
        push_num(&mut v, st.generation);
        return v;
    }
    if let Some(rest) = strip_prefix(req, b"get ") {
        let key = trim(rest);
        match lookup(st, key) {
            Some(v) => {
                let mut out = key.to_vec();
                out.push(b'=');
                out.extend_from_slice(&v);
                out
            }
            None => b"err: unset".to_vec(),
        }
    } else if req == b"roster-count" {
        let mut v = alloc::vec::Vec::new();
        push_num(&mut v, st.roster.len() as u64);
        v
    } else if let Some(rest) = strip_prefix(req, b"roster ") {
        let idx: usize = core::str::from_utf8(trim(rest))
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(usize::MAX);
        match st.roster.get(idx) {
            Some(r) => {
                let mut v = alloc::vec::Vec::new();
                v.extend_from_slice(r.name.as_bytes());
                v.extend_from_slice(if r.autostart {
                    b" autostart"
                } else {
                    b" manual"
                });
                v.extend_from_slice(if r.restart { b" restart" } else { b" once" });
                v
            }
            None => b"err: range".to_vec(),
        }
    } else {
        let _ = console;
        b"err: query?".to_vec()
    }
}

