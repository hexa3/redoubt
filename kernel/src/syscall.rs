use crate::kprintln;
use crate::paging;
use crate::task;
use crate::trap::TrapFrame;

pub fn dispatch(frame_ptr: *mut TrapFrame) -> *mut TrapFrame {
    let frame = unsafe { &mut *frame_ptr };
    kprintln!(
        "syscall {} args {:#x} {:#x} {:#x}",
        frame.rax,
        frame.rdi,
        frame.rsi,
        frame.rdx
    );
    match frame.rax {
        3 => {
            // debug write: rdi = ptr, rsi = len
            let len = (frame.rsi as usize).min(512);
            match copy_from_user(current_cr3(), frame.rdi, len) {
                Some(bytes) => {
                    let text = core::str::from_utf8(&bytes).unwrap_or("<binary>\n");
                    crate::console::write_str(text);
                    frame.rax = 0;
                }
                None => frame.rax = 1,
            }
        }
        2 => {
            kprintln!("[redoubt] task exited (code={:#x})", frame.rdi);
            loop {
                x86_64::instructions::hlt();
            }
        }
        other => {
            kprintln!("[redoubt] unknown syscall {other:#x}");
            frame.rax = u64::MAX;
        }
    }
    frame_ptr
}

// ------------------------------------------------------------------ helpers

fn current_cr3() -> x86_64::PhysAddr {
    x86_64::registers::control::Cr3::read().0.start_address()
}

/// read user memory through the trapping task's own page tables
fn copy_from_user(cr3: x86_64::PhysAddr, src: u64, len: usize) -> Option<alloc::vec::Vec<u8>> {
    // reject kernel addresses before walking page tables, `translate`
    // can see the shared kernel mappings too.
    if !task::user_range_valid(src, len) {
        return None;
    }
    let mut out = alloc::vec::Vec::with_capacity(len);
    for i in 0..len {
        let va = x86_64::VirtAddr::new(src + i as u64);
        let pa = paging::translate(cr3, va)?;
        let p = paging::phys_to_virt(pa).as_u64() as *const u8;
        out.push(unsafe { p.read() });
    }
    Some(out)
}

/// write kernel bytes into user memory with the same checks as
/// `copy_from_user`: the whole destination range has to be in user space
/// and be mapped before anything gets written.
fn copy_to_user(cr3: x86_64::PhysAddr, dst: u64, src: &[u8]) -> bool {
    if !task::user_range_valid(dst, src.len()) {
        return false;
    }
    for (i, b) in src.iter().enumerate() {
        let va = x86_64::VirtAddr::new(dst + i as u64);
        let Some(pa) = paging::translate(cr3, va) else {
            return false;
        };
        unsafe { (paging::phys_to_virt(pa).as_u64() as *mut u8).write(*b) };
    }
    true
}
