use core::sync::atomic::{AtomicU64, Ordering};

use x86_64::PhysAddr;

use bootloader_api::info::MemoryRegionKind;

pub struct FrameAllocator {
    regions: [(u64, u64); 32],
    n_regions: usize,
    cur: AtomicUsize,
    next_free: AtomicU64,
    allocated_frames: AtomicU64,
}

use core::sync::atomic::AtomicUsize;

const MIN_ADDR: u64 = 0x100_000; // stay above the bios/ebda stuff

static ALLOCATOR: spin::Once<spin::Mutex<FrameAllocator>> = spin::Once::new();

pub fn init(regions: &bootloader_api::info::MemoryRegions) {
    let mut regions_arr = [(0u64, 0u64); 32];
    let mut n = 0usize;
    for r in regions.iter() {
        if r.kind != MemoryRegionKind::Usable || n >= 32 {
            continue;
        }
        let start = (r.start.max(MIN_ADDR) + 4095) & !4095;
        let end = r.end & !4095;
        if start < end {
            regions_arr[n] = (start, end);
            n += 1;
        }
    }
    let first_free = regions_arr.first().map(|(s, _)| *s).unwrap_or(0);
    ALLOCATOR.call_once(|| {
        spin::Mutex::new(FrameAllocator {
            regions: regions_arr,
            n_regions: n,
            cur: AtomicUsize::new(0),
            next_free: AtomicU64::new(first_free),
            allocated_frames: AtomicU64::new(0),
        })
    });
}

/// allocate `count` frames next to each other. returns the physical address
pub fn alloc_frames(count: u64) -> Option<PhysAddr> {
    let mutex = ALLOCATOR.get()?;
    let count = count.max(1);
    let fa = mutex.lock();

    while fa.cur.load(Ordering::Relaxed) < fa.n_regions {
        let cur = fa.cur.load(Ordering::Relaxed);
        let (_, end) = fa.regions[cur];
        let aligned = (fa.next_free.load(Ordering::Relaxed) + 4095) & !4095;
        if aligned + count * 4096 <= end {
            fa.next_free
                .store(aligned + count * 4096, Ordering::Relaxed);
            fa.allocated_frames.fetch_add(count, Ordering::Relaxed);
            return Some(PhysAddr::new(aligned));
        }
        fa.cur.store(cur + 1, Ordering::Relaxed);
        if cur + 1 < fa.n_regions {
            fa.next_free.store(fa.regions[cur + 1].0, Ordering::Relaxed);
        }
    }
    None
}

/// (frames in use, total frames), for the boot logs
pub fn stats() -> (u64, u64) {
    match ALLOCATOR.get() {
        Some(m) => {
            let fa = m.lock();
            (
                fa.allocated_frames.load(Ordering::Relaxed),
                fa.regions[..fa.n_regions]
                    .iter()
                    .map(|(s, e)| (e - s) / 4096)
                    .sum(),
            )
        }
        None => (0, 0),
    }
}
