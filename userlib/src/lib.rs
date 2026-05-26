//! runtime for user programs

#![no_std]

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
