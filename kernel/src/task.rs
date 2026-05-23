use x86_64::structures::paging::PageTableFlags;
use x86_64::{PhysAddr, VirtAddr};

use crate::frame;
use crate::kprintln;
use crate::paging;

pub fn load_elf(cr3: PhysAddr, elf: &[u8]) -> u64 {
    if &elf[0..4] != b"\x7fELF" {
        panic!("not an elf");
    }
    let entry = rd(elf, 0x18);
    let phoff = rd(elf, 0x20) as usize;
    let phentsize = rd16(elf, 0x36) as usize;
    let phnum = rd16(elf, 0x38) as usize;
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        if rd32(elf, ph) != 1 {
            continue; // not PT_LOAD
        }
        let offset = rd(elf, ph + 8) as usize;
        let vaddr = rd(elf, ph + 16);
        let filesz = rd(elf, ph + 32) as usize;
        let memsz = rd(elf, ph + 40);
        let start = vaddr & !0xfff;
        let end = (vaddr + memsz + 0xfff) & !0xfff;
        let mut page = start;
        while page < end {
            let fr = frame::alloc_frames(1).unwrap();
            let flags = PageTableFlags::PRESENT
                | PageTableFlags::WRITABLE
                | PageTableFlags::USER_ACCESSIBLE;
            paging::map_page_in(cr3, VirtAddr::new(page), fr, flags).unwrap();
            page += 4096;
        }
        // copy the file bytes in, one byte at a time.
        for (i, byte) in elf[offset..offset + filesz].iter().enumerate() {
            let va = VirtAddr::new(vaddr + i as u64);
            let pa = paging::translate(cr3, va).unwrap();
            unsafe { (paging::phys_to_virt(pa).as_u64() as *mut u8).write(*byte) };
        }
    }
    entry
}

fn rd(elf: &[u8], off: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&elf[off..off + 8]);
    u64::from_le_bytes(b)
}

fn rd16(elf: &[u8], off: usize) -> u16 {
    let mut b = [0u8; 2];
    b.copy_from_slice(&elf[off..off + 2]);
    u16::from_le_bytes(b)
}

fn rd32(elf: &[u8], off: usize) -> u32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&elf[off..off + 4]);
    u32::from_le_bytes(b)
}
