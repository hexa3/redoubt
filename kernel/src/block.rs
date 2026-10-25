//! disk numbers used by `Cap::Block` and the block syscalls.
//! disk 0 is the ide boot disk, disk 1 the secondary master (the volume)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockError {
    NoDrive,
    Io,
    BadArgs,
}

/// check every backend. returns how many disks caps can use
pub fn init() -> usize {
    let ata = crate::ata::init();
    crate::nvme::init();
    ata
}

pub fn drive_present(idx: u64) -> bool {
    crate::ata::drive_present(idx)
}

pub fn drive_sectors(idx: u64) -> u64 {
    crate::ata::drive_sectors(idx)
}

pub fn read_sectors(idx: u64, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), BlockError> {
    crate::ata::read_sectors(idx, lba, count, buf).map_err(|_| BlockError::Io)
}

pub fn write_sectors(idx: u64, lba: u64, count: u16, buf: &[u8]) -> Result<(), BlockError> {
    crate::ata::write_sectors(idx, lba, count, buf).map_err(|_| BlockError::Io)
}
