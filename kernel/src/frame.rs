use bootloader_api::info::{MemoryRegionKind, MemoryRegions};

use crate::kprintln;

pub fn init(regions: &MemoryRegions) {
    for r in regions.iter() {
        if r.kind == MemoryRegionKind::Usable {
            kprintln!("usable: {:#x} - {:#x}", r.start, r.end);
        }
    }
}
