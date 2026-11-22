use alloc::vec::Vec;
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

fn table_of(entry: &PageTableEntry) -> &'static mut PageTable {
    let addr = phys_to_virt(entry.addr());
    unsafe { &mut *(addr.as_mut_ptr::<PageTable>()) }
}

fn next_table_mut(entry: &mut PageTableEntry) -> Option<&'static mut PageTable> {
    if entry.is_unused() {
        let frame = frame::alloc_frames(1)?;
        let vaddr = phys_to_virt(frame).as_mut_ptr::<u8>();
        unsafe { core::ptr::write_bytes(vaddr, 0, 4096) };
        // note 1: no NO_EXECUTE here, NX on the middle levels applies to everything below.
        // note 2: USER_ACCESSIBLE here, U/S gets ANDed across levels.
        entry.set_addr(
            frame,
            PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::USER_ACCESSIBLE,
        );
        tlb::flush_all();
    }
    Some(table_of(entry))
}

/// map `virt` -> the physical page with `phys` in the address space at
/// `pml4_phys`. the higher half has to match the kernel's mappings (see
/// `new_address_space`).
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
    let l4 = unsafe { &*(phys_to_virt(pml4_phys).as_ptr::<PageTable>()) };
    let e4 = &l4[virt.p4_index()];
    if e4.is_unused() {
        return None;
    }
    let l3 = table_of(e4);
    let e3 = &l3[virt.p3_index()];
    if e3.is_unused() {
        return None;
    }
    let l2 = table_of(e3);
    let e2 = &l2[virt.p2_index()];
    if e2.is_unused() {
        return None;
    }
    let l1 = table_of(e2);
    let e1 = &l1[virt.p1_index()];
    if e1.is_unused() {
        return None;
    }
    Some(e1.addr() + virt.page_offset().into())
}

/// every live address space (pml4 physical addresses), including the
/// kernel's own. kernel stacks get mapped into all of them.
static ADDRESS_SPACES: spin::Mutex<Vec<PhysAddr>> = spin::Mutex::new(Vec::new());

/// kernel stack allocations: (stack base VA, frames base PA, page count)
/// gets mapped into every address space, now and later.
static KSTACKS: spin::Mutex<Vec<(u64, PhysAddr, u64)>> = spin::Mutex::new(Vec::new());

pub fn register_address_space(pml4: PhysAddr) {
    let mut spaces = ADDRESS_SPACES.lock();
    if !spaces.contains(&pml4) {
        spaces.push(pml4);
    }
}

/// switch back to the kernel's own address space (registered first at boot)
/// park_idle uses this.
pub fn activate_kernel_space() {
    let spaces = ADDRESS_SPACES.lock();
    let Some(kernel) = spaces.first().copied() else {
        return;
    };
    drop(spaces);
    unsafe { core::arch::asm!("mov cr3, {}", in(reg) kernel.as_u64(), options(nostack)) };
}

/// map a new kernel stack into every registered address space
/// and remember it.
pub fn register_kstack(stack_base: VirtAddr, frames_base: PhysAddr, pages: u64) -> Result<(), ()> {
    let spaces = ADDRESS_SPACES.lock();
    let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE;
    for i in 0..pages {
        let va = VirtAddr::new(stack_base.as_u64() + i * 4096);
        let pa = PhysAddr::new(frames_base.as_u64() + i * 4096);
        for &pml4 in spaces.iter() {
            if map_page_in(pml4, va, pa, flags).is_err() {
                // no task owns this stack until it's registered. undo
                // leaves we might have put in, then let the caller return
                // the frames instead of turning low memory into a
                // kernel panic.
                for j in 0..=i {
                    let undo_va = VirtAddr::new(stack_base.as_u64() + j * 4096);
                    for &undo_pml4 in spaces.iter() {
                        unmap_page_in(undo_pml4, undo_va);
                    }
                }
                return Err(());
            }
        }
    }
    drop(spaces);
    KSTACKS
        .lock()
        .push((stack_base.as_u64(), frames_base, pages));
    Ok(())
}

/// unmap a kernel stack from every address space and forget about it. only
/// call this once the owning task can't run on that stack anymore (see the
/// reaper rules).
pub fn unregister_kstack(stack_base: VirtAddr, pages: u64) {
    let base = stack_base.as_u64();
    {
        let spaces = ADDRESS_SPACES.lock();
        for i in 0..pages {
            let va = VirtAddr::new(base + i * 4096);
            for &pml4 in spaces.iter() {
                unmap_page_in(pml4, va);
            }
        }
    }
    KSTACKS.lock().retain(|&(b, _, _)| b != base);
}

/// free every page under pml4 slot 0 (the user part): leaf
/// frames, all the middle table pages, and the pml4 frame itself.
/// the shared higher half (slots 1..511) is left alone.
///
/// can't be the active address space unless you only touch it through
/// the physmap (that's how i always touch it anyway).
fn free_user_subtree(pml4: PhysAddr) {
    /// walk a private subtree. `level` counts table levels under the
    /// pml4 (3 = pdpt ... 1 = pt), leaf entries are at level 1.
    fn walk(table_phys: PhysAddr, level: u32, guard: u32) {
        if guard == 0 {
            return; // just in case, can't happen with how i build them
        }
        let table = unsafe { &mut *(phys_to_virt(table_phys).as_mut_ptr::<PageTable>()) };
        for entry in table.iter_mut() {
            if entry.is_unused() {
                continue;
            }
            let flags = entry.flags();
            if !flags.contains(PageTableFlags::HUGE_PAGE) && level > 1 {
                let child = entry.addr();
                walk(child, level - 1, guard - 1);
            }
            // every frame under us is ours: leaves are user pages, this
            // level's tables came from next_table_mut
            frame::free_frames(entry.addr(), 1);
            entry.set_unused();
        }
    }
    // slot 0 only: levels pml4->pdpt->pd->pt = level 4..1, start from level 4
    fn walk_root(pml4: PhysAddr) {
        let table = unsafe { &mut *(phys_to_virt(pml4).as_mut_ptr::<PageTable>()) };
        let e = &mut table[0];
        if !e.is_unused() {
            walk(e.addr(), 3, 8);
            frame::free_frames(e.addr(), 1); // pdpt
            e.set_unused();
        }
        frame::free_frames(pml4, 1); // the pml4 itself
    }
    walk_root(pml4);
}

/// tear down a dead task's address space: free its user frames and tables, and
/// unregister it.
pub fn destroy_address_space(pml4: PhysAddr) {
    free_user_subtree(pml4);
    ADDRESS_SPACES.lock().retain(|&p| p != pml4);
}

/// map every registered kernel stack into the new address space.
/// call this before registering the new space itself
fn replay_kstacks(pml4: PhysAddr) -> Result<(), ()> {
    let kstacks = KSTACKS.lock();
    let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE;
    for &(base, frames_base, pages) in kstacks.iter() {
        for i in 0..pages {
            map_page_in(
                pml4,
                VirtAddr::new(base + i * 4096),
                PhysAddr::new(frames_base.as_u64() + i * 4096),
                flags,
            )?;
        }
    }
    Ok(())
}

/// make a new address space: user range (pml4 slot 0, VAs < 512 GiB)
/// empty, every other slot copied from the kernel's table. note: the
/// bootloader maps our kernel at phys+2^40 => PML4 index 2, which is not
/// in the higher half.
pub fn new_address_space() -> Option<PhysAddr> {
    let new_frame = frame::alloc_frames(1)?;
    unsafe { core::ptr::write_bytes(phys_to_virt(new_frame).as_mut_ptr::<u8>(), 0, 4096) };
    let new_l4 = unsafe { &mut *(phys_to_virt(new_frame).as_mut_ptr::<PageTable>()) };
    let cur = current_pml4();
    for i in 1..512 {
        new_l4[i] = cur[i].clone();
    }
    // kernel stacks are per task and get allocated after their owner's space
    // exists. map all the other tasks' stacks in here too.
    if replay_kstacks(new_frame).is_err() {
        free_user_subtree(new_frame);
        return None;
    }
    register_address_space(new_frame);
    Some(new_frame)
}

/// next free virtual address in the uncached device window (0 = not
/// picked yet). the window is one higher half pml4 slot nobody else uses.
static MMIO_NEXT: AtomicU64 = AtomicU64::new(0);
static MMIO_END: AtomicU64 = AtomicU64::new(0);

/// map `len` bytes of device registers at physical `phys` into the kernel's
/// uncached device window and return the virtual address of `phys`.
///
/// the physical memory map from the bootloader is write-back cached,
/// which is wrong for device registers when the firmware's MTRRs don't
/// already make the range uncached. this mapping sets PCD|PWT (UC).
///
/// boot only: has to run before the first address space is registered.
pub fn map_mmio(phys: u64, len: u64) -> Option<VirtAddr> {
    assert!(
        ADDRESS_SPACES.lock().is_empty(),
        "map_mmio after address spaces exist"
    );
    if MMIO_NEXT.load(Ordering::Relaxed) == 0 {
        // pick an empty higher half slot, away from the kernel stack
        // region (task.rs) and whatever the bootloader already put there.
        let l4 = current_pml4();
        let kstack_slot = VirtAddr::new(0xFFFF_C000_0000_0000).p4_index();
        let slot = (400..510).find(|&i| {
            x86_64::structures::paging::PageTableIndex::new(i as u16) != kstack_slot
                && l4[i].is_unused()
        })?;
        let base = 0xFFFF_0000_0000_0000u64 | ((slot as u64) << 39);
        MMIO_NEXT.store(base, Ordering::Relaxed);
        MMIO_END.store(base + (1u64 << 39), Ordering::Relaxed);
    }
    let first = phys & !0xfff;
    let pages = (phys + len.max(1) - first).div_ceil(4096);
    let virt = MMIO_NEXT.load(Ordering::Relaxed);
    if virt + pages * 4096 > MMIO_END.load(Ordering::Relaxed) {
        return None;
    }
    let flags = PageTableFlags::PRESENT
        | PageTableFlags::WRITABLE
        | PageTableFlags::NO_CACHE
        | PageTableFlags::WRITE_THROUGH;
    for i in 0..pages {
        map_page_in(
            Cr3::read().0.start_address(),
            VirtAddr::new(virt + i * 4096),
            PhysAddr::new(first + i * 4096),
            flags,
        )
        .ok()?;
    }
    MMIO_NEXT.store(virt + pages * 4096, Ordering::Relaxed);
    Some(VirtAddr::new(virt + (phys - first)))
}
