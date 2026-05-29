//! runtime for user programs

#![no_std]

extern crate alloc;

pub mod sys {
    pub const SYS_EXIT: u64 = 2;
    pub const SYS_DEBUG_WRITE: u64 = 3;

    pub unsafe fn syscall3(n: u64, a0: u64, a1: u64, a2: u64) -> u64 {
        let ret: u64;
        unsafe {
            core::arch::asm!(
                "int 0x80",
                inlateout("rax") n => ret,
                in("rdi") a0,
                in("rsi") a1,
                in("rdx") a2,
                options(nostack)
            );
        }
        ret
    }

    pub fn debug_write(b: &[u8]) -> u64 {
        unsafe { syscall3(SYS_DEBUG_WRITE, b.as_ptr() as u64, b.len() as u64, 0) }
    }

    pub fn exit(code: u64) -> ! {
        unsafe { syscall3(SYS_EXIT, code, 0, 0) };
        loop {
            core::hint::spin_loop();
        }
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // print it and die. there's no unwinding in no_std anyway.
    sys::debug_write(b"userspace panic: ");
    let _ = info;
    sys::exit(101)
}

extern "Rust" {
    fn main() -> !;
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    unsafe { main() }
}

// ------------------------------------------------------------- allocator

/// 1 MiB bump arena per process. it's in .bss (MaybeUninit keeps it
/// out of the file), the kernel zeroes every page it maps.
const HEAP_SIZE: usize = 1024 * 1024;
struct BumpAlloc {
    head: core::sync::atomic::AtomicUsize,
}

unsafe impl core::alloc::GlobalAlloc for BumpAlloc {
    unsafe fn alloc(&self, layout: core::alloc::Layout) -> *mut u8 {
        let base = core::ptr::addr_of!(HEAP) as *const u8 as usize;
        let mut head = self.head.load(core::sync::atomic::Ordering::Relaxed);
        loop {
            // a request with a giant alignment or size has to fail cleanly,
            // never wrap around into a small offset that looks fine and hand out
            // memory from the arena that overlaps.
            let Some(start) = base.checked_add(head) else {
                return core::ptr::null_mut();
            };
            let align_mask = layout.align() - 1;
            let Some(padded) = start.checked_add(align_mask) else {
                return core::ptr::null_mut();
            };
            let aligned = padded & !align_mask;
            let Some(end) = aligned.checked_add(layout.size()) else {
                return core::ptr::null_mut();
            };
            let Some(next) = end.checked_sub(base) else {
                return core::ptr::null_mut();
            };
            if next > HEAP_SIZE {
                return core::ptr::null_mut();
            }
            match self.head.compare_exchange_weak(
                head,
                next,
                core::sync::atomic::Ordering::Relaxed,
                core::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return aligned as *mut u8,
                Err(h) => head = h,
            }
        }
    }

    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: core::alloc::Layout) {
        // bump: never freed, fine for small demo programs
    }
}

static mut HEAP: core::mem::MaybeUninit<[u8; HEAP_SIZE]> = core::mem::MaybeUninit::uninit();

#[global_allocator]
static ALLOC: BumpAlloc = BumpAlloc {
    head: core::sync::atomic::AtomicUsize::new(0),
};
