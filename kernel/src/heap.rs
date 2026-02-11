use x86_64::structures::paging::PageTableFlags;
use x86_64::VirtAddr;

use linked_list_allocator::LockedHeap;

#[global_allocator]
static ALLOCATOR: LockedHeap = LockedHeap::empty();

pub fn init() {
    // 1 MiB should be plenty
    for i in 0..256 {
        let frame = crate::frame::alloc_frames(1).unwrap();
        let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE;
        crate::paging::map_page(VirtAddr::new(0x7000_0000_0000 + i * 4096), frame, flags);
    }
    unsafe {
        ALLOCATOR
            .lock()
            .init(0x7000_0000_0000 as *mut u8, 1024 * 1024)
    };
}
