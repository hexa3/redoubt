use crate::kprintln;

pub fn check_elf(elf: &[u8]) {
    if &elf[0..4] != b"\x7fELF" {
        kprintln!("not an elf!");
        return;
    }
    let entry = rd(elf, 0x18);
    let phnum = rd16(elf, 0x38);
    kprintln!("elf ok, entry {:#x}, {} program headers", entry, phnum);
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
