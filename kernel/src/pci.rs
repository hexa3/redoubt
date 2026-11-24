//! pci config space through the old 0xCF8/0xCFC ports.
//! covers the first 256 bytes of every function, that's all the storage
//! drivers need (ids, class codes, BARs and the command register).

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

pub fn write32(f: Function, off: u8, val: u32) {
    unsafe {
        Port::<u32>::new(0xCF8).write(address(f, off));
        Port::<u32>::new(0xCFC).write(val);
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
                if func == 0 && read32(f, 0x0C) & (0x80 << 16) == 0 {
                    break;
                }
            }
        }
    }
    None
}

/// physical base of memory BAR `n` (64 bit BARs too). None for io BARs
pub fn memory_bar(f: Function, n: u8) -> Option<u64> {
    let off = 0x10 + n * 4;
    let lo = read32(f, off);
    if lo & 1 != 0 {
        return None;
    }
    let mut base = (lo & !0xf) as u64;
    if (lo >> 1) & 0b11 == 0b10 {
        base |= (read32(f, off + 4) as u64) << 32;
    }
    (base != 0).then_some(base)
}

/// turn on memory decoding and bus mastering (DMA), turn off old INTx:
/// the drivers here poll. firmware usually turns bus mastering off at
/// ExitBootServices.
pub fn enable_mmio_dma(f: Function) {
    const MEM: u32 = 1 << 1;
    const BUS_MASTER: u32 = 1 << 2;
    const INTX_DISABLE: u32 = 1 << 10;
    let cmd = read32(f, 0x04);
    // keep the low 16 bits (command), never write status bits back as 1s
    let new = (cmd & 0xffff) | MEM | BUS_MASTER | INTX_DISABLE;
    write32(f, 0x04, new);
}
