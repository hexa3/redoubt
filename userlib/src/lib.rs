//! runtime for user programs

#![no_std]

extern crate alloc;

pub mod sys {
    // has to match kernel/src/syscall.rs num::*
    pub const SYS_YIELD: u64 = 1;
    pub const SYS_EXIT: u64 = 2;
    pub const SYS_DEBUG_WRITE: u64 = 3;
    pub const SYS_SLEEP: u64 = 15;
    pub const SYS_SET_NAME: u64 = 12;
    pub const SYS_TICKS: u64 = 11;

    /// all the registers a syscall gives back (blocking calls get woken with
    /// reply data put in the argument registers).
    #[derive(Debug, Clone, Copy)]
    pub struct Ret {
        pub rax: u64,
        pub a0: u64,
        pub a1: u64,
        pub a2: u64,
        pub a3: u64,
        pub a4: u64,
        pub a5: u64,
    }

    /// number in rax, args in rdi,rsi,rdx,r10,r8,r9 (all six)
    ///
    /// # Safety
    ///
    /// this does a raw kernel syscall. callers have to follow the
    /// syscall's rules for pointers, caps and lifetimes. use
    /// the typed wrappers in this file whenever there is one.
    #[inline]
    pub unsafe fn raw_full(n: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> Ret {
        use core::arch::asm;
        let mut rax_out: u64;
        let mut rdi_out: u64;
        let mut rsi_out: u64;
        let mut rdx_out: u64;
        let mut r10_out: u64;
        let mut r8_out: u64;
        let mut r9_out: u64;
        unsafe {
            asm!(
                "int 0x80",
                inlateout("rax") n => rax_out,
                inlateout("rdi") a0 => rdi_out,
                inlateout("rsi") a1 => rsi_out,
                inlateout("rdx") a2 => rdx_out,
                inlateout("r10") a3 => r10_out,
                inlateout("r8") a4 => r8_out,
                inlateout("r9") a5 => r9_out,
                options(nostack)
            );
        }
        Ret {
            rax: rax_out,
            a0: rdi_out,
            a1: rsi_out,
            a2: rdx_out,
            a3: r10_out,
            a4: r8_out,
            a5: r9_out,
        }
    }

    pub fn debug_write(b: &[u8]) -> u64 {
        unsafe {
            raw_full(
                SYS_DEBUG_WRITE,
                b.as_ptr() as u64,
                b.len() as u64,
                0,
                0,
                0,
                0,
            )
            .rax
        }
    }

    /// print as is: no [tid] prefix, no newline fixing
    pub fn debug_write_raw(b: &[u8]) -> u64 {
        unsafe {
            raw_full(
                SYS_DEBUG_WRITE,
                b.as_ptr() as u64,
                b.len() as u64,
                1,
                0,
                0,
                0,
            )
            .rax
        }
    }

    pub fn yield_now() {
        unsafe { raw_full(SYS_YIELD, 0, 0, 0, 0, 0, 0) };
    }

    pub fn exit(code: u64) -> ! {
        unsafe { raw_full(SYS_EXIT, code, 0, 0, 0, 0, 0) };
        loop {
            core::hint::spin_loop();
        }
    }
}

/// system tick count (100 Hz), only goes up
pub fn ticks() -> u64 {
    unsafe { sys::raw_full(sys::SYS_TICKS, 0, 0, 0, 0, 0, 0).rax }
}

/// name this task (the kernel cuts it to 16 printable chars)
pub fn set_name(name: &str) -> bool {
    let b = name.as_bytes();
    let r = unsafe {
        sys::raw_full(
            sys::SYS_SET_NAME,
            b.as_ptr() as u64,
            b.len() as u64,
            0,
            0,
            0,
            0,
        )
    };
    r.rax == 0
}

/// sleep for at least `ticks` timer ticks. wakes with E_OK
pub fn sleep(ticks: u64) -> Result<(), u64> {
    let r = unsafe { sys::raw_full(sys::SYS_SLEEP, ticks, 0, 0, 0, 0, 0) };
    if r.rax == 0 {
        Ok(())
    } else {
        Err(r.rax)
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
