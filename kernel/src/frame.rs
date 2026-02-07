use bootloader_api::info::{MemoryRegionKind, MemoryRegions};
use x86_64::PhysAddr;

pub struct FrameAllocator {
    regions: [(u64, u64); 32],
    n_regions: usize,
    cur: usize,
    next_free: u64,
}

static mut FRAMES: FrameAllocator = FrameAllocator {
    regions: [(0, 0); 32],
    n_regions: 0,
    cur: 0,
    next_free: 0,
};

const MIN_ADDR: u64 = 0x100_000; // stay above the bios/ebda stuff

pub fn init(regions: &MemoryRegions) {
    let fa = unsafe { &mut *(&raw mut FRAMES) };
    for r in regions.iter() {
        if r.kind != MemoryRegionKind::Usable || fa.n_regions >= 32 {
            continue;
        }
        let start = (r.start.max(MIN_ADDR) + 4095) & !4095;
        let end = r.end & !4095;
        if start < end {
            fa.regions[fa.n_regions] = (start, end);
            fa.n_regions += 1;
        }
    }
    fa.next_free = fa.regions[0].0;
}

/// Allocate `count` frames next to each other
pub fn alloc_frames(count: u64) -> Option<PhysAddr> {
    let fa = unsafe { &mut *(&raw mut FRAMES) };
    while fa.cur < fa.n_regions {
        let (_, end) = fa.regions[fa.cur];
        if fa.next_free + (count - 1) * 4096 <= end {
            let ret = fa.next_free;
            fa.next_free += count * 4096;
            return Some(PhysAddr::new(ret));
        }
        fa.cur += 1;
        if fa.cur < fa.n_regions {
            fa.next_free = fa.regions[fa.cur].0;
        }
    }
    None
}
