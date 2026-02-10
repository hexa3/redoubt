use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::instructions::tlb;
use x86_64::registers::control::Cr3;
use x86_64::structures::paging::page_table::PageTableEntry;
use x86_64::structures::paging::{PageTable, PageTableFlags, PhysFrame, Size4KiB};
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

/// unmap `virt` in the address space at `pml4_phys`.
/// only leaf entries, it never frees page table pages. freeing tables is
/// destroy_address_space's job, and only for the user part (pml4 slot 0).
pub fn unmap_page_in(pml4_phys: PhysAddr, virt: VirtAddr) {
    let l4 = unsafe { &mut *(phys_to_virt(pml4_phys).as_mut_ptr::<PageTable>()) };
    let e4 = &mut l4[virt.p4_index()];
    if e4.is_unused() {
        return;
    }
    let l3 = table_of(e4);
    let e3 = &mut l3[virt.p3_index()];
    if e3.is_unused() {
        return;
    }
    let l2 = table_of(e3);
    let e2 = &mut l2[virt.p2_index()];
    if e2.is_unused() {
        return;
    }
    let l1 = table_of(e2);
    l1[virt.p1_index()].set_unused();
    tlb::flush_all();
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

fn table_of(entry: &PageTableEntry) -> &'static mut PageTable {
    let addr = phys_to_virt(entry.addr());
    unsafe { &mut *(addr.as_mut_ptr::<PageTable>()) }
}

fn next_table_mut(entry: &mut PageTableEntry) -> Option<&'static mut PageTable> {
    if entry.is_unused() {
        let frame = frame::alloc_frames(1)?;
        let vaddr = phys_to_virt(frame).as_mut_ptr::<u8>();
        unsafe { core::ptr::write_bytes(vaddr, 0, 4096) };
        entry.set_addr(frame, PageTableFlags::PRESENT | PageTableFlags::WRITABLE);
        tlb::flush_all();
    }
    Some(table_of(entry))
}

/// map `virt` -> the physical page with `phys` in the address space at
/// `pml4_phys`.
pub fn map_page_in(
    pml4_phys: PhysAddr,
    virt: VirtAddr,
    phys: PhysAddr,
    flags: PageTableFlags,
) -> Result<(), ()> {
    let frame = PhysFrame::<Size4KiB>::containing_address(phys);
    let l4 = unsafe { &mut *(phys_to_virt(pml4_phys).as_mut_ptr::<PageTable>()) };
    let l3 = next_table_mut(&mut l4[virt.p4_index()]).ok_or(())?;
    let l2 = next_table_mut(&mut l3[virt.p3_index()]).ok_or(())?;
    let l1 = next_table_mut(&mut l2[virt.p2_index()]).ok_or(())?;
    l1[virt.p1_index()].set_frame(frame, flags);
    tlb::flush_all();
    Ok(())
}

pub fn map_page(virt: VirtAddr, phys: PhysAddr, flags: PageTableFlags) {
    let pml4 = Cr3::read().0.start_address();
    map_page_in(pml4, virt, phys, flags).expect("out of frames while mapping kernel page");
}
