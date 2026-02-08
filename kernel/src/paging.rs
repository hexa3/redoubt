use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::{PhysAddr, VirtAddr};

pub static PHYS_OFFSET: AtomicU64 = AtomicU64::new(0);

pub fn set_phys_offset(off: u64) {
    PHYS_OFFSET.store(off, Ordering::Relaxed);
}

pub fn phys_to_virt(p: PhysAddr) -> VirtAddr {
    VirtAddr::new(p.as_u64() + PHYS_OFFSET.load(Ordering::Relaxed))
}
