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

