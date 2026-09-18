//! pci config space through the old 0xCF8/0xCFC ports.
//! only the first 256 bytes of every function, should be enough to find
//! the storage controller.

use x86_64::instructions::port::Port;

#[derive(Clone, Copy)]
pub struct Function {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
}

fn address(f: Function, off: u8) -> u32 {
    0x8000_0000
        | (f.bus as u32) << 16
        | (f.dev as u32) << 11
        | (f.func as u32) << 8
        | (off as u32 & 0xfc)
}

pub fn read32(f: Function, off: u8) -> u32 {
    unsafe {
        Port::<u32>::new(0xCF8).write(address(f, off));
        Port::<u32>::new(0xCFC).read()
    }
}

/// first function with a matching class/subclass/prog-if
pub fn find_class(class: u8, subclass: u8, prog_if: u8) -> Option<Function> {
    // todo: this walks all 256 buses every time, could follow the bridges instead
    for bus in 0..=255u8 {
        for dev in 0..32u8 {
            for func in 0..8u8 {
                let f = Function { bus, dev, func };
                let id = read32(f, 0x00);
                if id & 0xffff == 0xffff {
                    if func == 0 {
                        break; // nothing in this slot
                    }
                    continue;
                }
                let cls = read32(f, 0x08);
                if (cls >> 24) as u8 == class
                    && (cls >> 16) as u8 == subclass
                    && (cls >> 8) as u8 == prog_if
                {
                    return Some(f);
                }
                // header type bit 7: multi function device
            }
        }
    }
    None
}

/// physical base of memory BAR `n`. None for io BARs
pub fn memory_bar(f: Function, n: u8) -> Option<u64> {
    let off = 0x10 + n * 4;
    let lo = read32(f, off);
    if lo & 1 != 0 {
        return None;
    }
    let base = (lo & !0xf) as u64;
    (base != 0).then_some(base)
}

