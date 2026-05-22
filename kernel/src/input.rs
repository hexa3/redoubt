//! ps/2 keyboard input.
//!
//! IRQ1 (interrupts.rs) gives us raw scancodes, this file turns them
//! into bytes, and either hands them to a waiting reader right away or queues
//! them for the next SYS_INPUT_READ. decoding is super basic:
//! scancode set 1, us layout, shift, and extended (E0) keys
//! ignored. enough to type commands, it's not a real usb hid thing

use alloc::collections::VecDeque;
use core::sync::atomic::{AtomicBool, Ordering};

const QUEUE_CAP: usize = 256;

static QUEUE: spin::Mutex<VecDeque<u8>> = spin::Mutex::new(VecDeque::new());
static SHIFT: AtomicBool = AtomicBool::new(false);
static CTRL: AtomicBool = AtomicBool::new(false);
static EXTENDED: AtomicBool = AtomicBool::new(false);

// my own key values, control bytes outside the printable range.
const KEY_UP: u8 = 0x80;
const KEY_DOWN: u8 = 0x81;

/// scancode set 1 MAKE code to an ascii byte, with shift
/// None for shift/ctrl and anything i don't handle
fn decode(sc: u8) -> Option<u8> {
    // todo: us layout only
    let sh = SHIFT.load(Ordering::Relaxed);
    let c = match sc {
        // number row
        0x02 => b'1',
        0x03 => b'2',
        0x04 => b'3',
        0x05 => b'4',
        0x06 => b'5',
        0x07 => b'6',
        0x08 => b'7',
        0x09 => b'8',
        0x0a => b'9',
        0x0b => b'0',
        0x0c => b'-',
        0x0d => b'=',
        0x0e => 0x08, // backspace
        0x0f => b'\t',
        // top letter row
        0x10 => b'q',
        0x11 => b'w',
        0x12 => b'e',
        0x13 => b'r',
        0x14 => b't',
        0x15 => b'y',
        0x16 => b'u',
        0x17 => b'i',
        0x18 => b'o',
        0x19 => b'p',
        0x1a => b'[',
        0x1b => b']',
        0x1c => b'\n', // enter
        // home row
        0x1e => b'a',
        0x1f => b's',
        0x20 => b'd',
        0x21 => b'f',
        0x22 => b'g',
        0x23 => b'h',
        0x24 => b'j',
        0x25 => b'k',
        0x26 => b'l',
        0x27 => b';',
        0x28 => b'\'',
        0x29 => b'`',
        0x2b => b'\\',
        // bottom letter row
        0x2c => b'z',
        0x2d => b'x',
        0x2e => b'c',
        0x2f => b'v',
        0x30 => b'b',
        0x31 => b'n',
        0x32 => b'm',
        0x33 => b',',
        0x34 => b'.',
        0x35 => b'/',
        0x39 => b' ',
        _ => return None,
    };
    if CTRL.load(Ordering::Relaxed) && c.is_ascii_alphabetic() {
        return Some(c & 0x1f); // ascii control chars: ctrl-c, ctrl-u, ...
    }
    Some(if sh { unshift(c) } else { c })
}

fn unshift(c: u8) -> u8 {
    match c {
        b'1' => b'!',
        b'2' => b'@',
        b'3' => b'#',
        b'4' => b'$',
        b'5' => b'%',
        b'6' => b'^',
        b'7' => b'&',
        b'8' => b'*',
        b'9' => b'(',
        b'0' => b')',
        b'-' => b'_',
        b'=' => b'+',
        b'[' => b'{',
        b']' => b'}',
        b';' => b':',
        b'\'' => b'"',
        b'`' => b'~',
        b'\\' => b'|',
        b',' => b'<',
        b'.' => b'>',
        b'/' => b'?',
        c if c.is_ascii_lowercase() => c - b'a' + b'A',
        other => other,
    }
}

pub fn on_scancode(sc: u8) {
    // extended set 1 keys start with E0. keep up and down, throw away
    // every other extended key.
    if sc == 0xe0 {
        EXTENDED.store(true, Ordering::Relaxed);
        return;
    }
    if EXTENDED.swap(false, Ordering::Relaxed) {
        if sc & 0x80 == 0 {
            match sc {
                0x48 => enqueue(KEY_UP),
                0x50 => enqueue(KEY_DOWN),
                _ => {}
            }
        }
        return;
    }

    if sc == 0x2a || sc == 0x36 {
        SHIFT.store(true, Ordering::Relaxed);
        return;
    }
    if sc == 0xaa || sc == 0xb6 {
        SHIFT.store(false, Ordering::Relaxed);
        return;
    }
    if sc == 0x1d {
        CTRL.store(true, Ordering::Relaxed);
        return;
    }
    if sc == 0x9d {
        CTRL.store(false, Ordering::Relaxed);
        return;
    }

    let is_break = sc & 0x80 != 0;
    if is_break {
        return; // key releases don't matter to us
    }
    let Some(byte) = decode(sc) else { return };

    enqueue(byte);
}

fn enqueue(byte: u8) {
    {
        let mut q = QUEUE.lock();
        if q.len() >= QUEUE_CAP {
            q.pop_front(); // drop the oldest instead of growing forever
        }
        q.push_back(byte);
    }
}

/// Bytes waiting
pub fn pending() -> usize {
    QUEUE.lock().len()
}
