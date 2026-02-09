use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::registers::control::Cr3;
use x86_64::structures::paging::{
    FrameAllocator, Mapper, OffsetPageTable, Page, PageTable, PageTableFlags, PhysFrame, Size4KiB,
};
use x86_64::{PhysAddr, VirtAddr};

use crate::frame;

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

pub fn translate(pml4_phys: PhysAddr, virt: VirtAddr) -> Option<PhysAddr> {
    let a = unsafe { &*(phys_to_virt(pml4_phys).as_ptr::<PageTable>()) };
    let b = &a[virt.p4_index()];
    if b.is_unused() {
        return None;
    }
    let c = unsafe { &*(phys_to_virt(b.addr()).as_ptr::<PageTable>()) };
    let d = &c[virt.p3_index()];
    if d.is_unused() {
        return None;
    }
    let e = unsafe { &*(phys_to_virt(d.addr()).as_ptr::<PageTable>()) };
    let f = &e[virt.p2_index()];
    if f.is_unused() {
        return None;
    }
    let g = unsafe { &*(phys_to_virt(f.addr()).as_ptr::<PageTable>()) };
    let h = &g[virt.p1_index()];
    if h.is_unused() {
        return None;
    }
    Some(h.addr() + virt.page_offset().into())
}

struct FrameAlloc;

unsafe impl FrameAllocator<Size4KiB> for FrameAlloc {
    fn allocate_frame(&mut self) -> Option<PhysFrame<Size4KiB>> {
        frame::alloc_frames(1).map(PhysFrame::containing_address)
    }
}

pub fn map_page(virt: VirtAddr, phys: PhysAddr, flags: PageTableFlags) {
    let mut mapper =
        unsafe { OffsetPageTable::new(current_pml4(), phys_to_virt(PhysAddr::new(0))) };
    let page = Page::<Size4KiB>::containing_address(virt);
    let frame = PhysFrame::containing_address(phys);
    unsafe {
        mapper
            .map_to(page, frame, flags, &mut FrameAlloc)
            .unwrap()
            .flush();
    }
}
