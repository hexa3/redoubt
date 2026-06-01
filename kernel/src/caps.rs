//! capabilities and each task's cap table
//!
//! a capability is a reference to a kernel object that only the kernel
//! can make, plus a rights mask. user code only sees slot numbers, all
//! the checking happens here in the kernel.

pub const CAP_TABLE_SIZE: usize = 32;

pub const R_READ: u64 = 1 << 0;
pub const R_WRITE: u64 = 1 << 1;
/// can give this cap (or a weaker copy) to someone else
pub const R_GRANT: u64 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    /// permission to use an ipc endpoint
    Endpoint { endpoint: u64, rights: u64 },
    /// permission over a range of physical frames. not used yet, it's for
    /// the memory grant syscall later.
    #[allow(dead_code)]
    Memory {
        base_paddr: u64,
        pages: u64,
        rights: u64,
    },
    /// permission over a disk's lba range `[lba_start, lba_start + lbas)`
    /// block caps can only shrink: a derived block cap only ever
    /// covers the overlap of its parent's range and the one you asked for.
    Block {
        disk: u64,
        lba_start: u64,
        lbas: u64,
        rights: u64,
    },
}

impl Cap {
    pub fn rights(&self) -> u64 {
        match *self {
            Cap::Endpoint { rights, .. }
            | Cap::Memory { rights, .. }
            | Cap::Block { rights, .. } => rights,
        }
    }
}
