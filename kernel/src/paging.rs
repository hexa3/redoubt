use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::registers::control::Cr3;
use x86_64::structures::paging::PageTable;
use x86_64::{PhysAddr, VirtAddr};

pub static PHYS_OFFSET: AtomicU64 = AtomicU64::new(0);

pub fn set_phys_offset(off: u64) {
    PHYS_OFFSET.store(off, Ordering::Relaxed);
}

pub fn phys_to_virt(p: PhysAddr) -> VirtAddr {
    VirtAddr::new(p.as_u64() + PHYS_OFFSET.load(Ordering::Relaxed))
}

/// physical page table of the address space that's active right now
pub fn current_pml4() -> &'static mut PageTable {
    let (frame, _) = Cr3::read();
    unsafe { &mut *(phys_to_virt(frame.start_address()).as_mut_ptr::<PageTable>()) }
}

// index into the table at some level (0 = PT, 3 = PML4)
fn idx(v: VirtAddr, level: u64) -> usize {
    ((v.as_u64() >> (9 * level)) & 0x1ff) as usize
}

pub fn translate(pml4_phys: PhysAddr, virt: VirtAddr) -> Option<PhysAddr> {
    let a = unsafe { &*(phys_to_virt(pml4_phys).as_ptr::<PageTable>()) };
    let b = &a[idx(virt, 3)];
    if b.is_unused() {
        return None;
    }
    let c = unsafe { &*(phys_to_virt(b.addr()).as_ptr::<PageTable>()) };
    let d = &c[idx(virt, 2)];
    if d.is_unused() {
        return None;
    }
    let e = unsafe { &*(phys_to_virt(d.addr()).as_ptr::<PageTable>()) };
    let f = &e[idx(virt, 1)];
    if f.is_unused() {
        return None;
    }
    let g = unsafe { &*(phys_to_virt(f.addr()).as_ptr::<PageTable>()) };
    let h = &g[idx(virt, 0)];
    if h.is_unused() {
        return None;
    }
    Some(h.addr() + virt.page_offset().into())
}
