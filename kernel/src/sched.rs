use alloc::collections::VecDeque;
use core::arch::asm;

use x86_64::VirtAddr;

use crate::gdt;
use crate::interrupts::{self, PICS};
use crate::kprintln;
use crate::syscall;
use crate::task::{self, TaskState};
use crate::trap;
use crate::trap::TrapFrame;

static CURRENT: spin::Mutex<Option<usize>> = spin::Mutex::new(None);
static READY: spin::Mutex<VecDeque<usize>> = spin::Mutex::new(VecDeque::new());

pub fn current() -> Option<usize> {
    *CURRENT.lock()
}

pub fn set_current(id: Option<usize>) {
    *CURRENT.lock() = id;
}

pub fn make_ready(tid: usize, front: bool) {
    let mut q = READY.lock();
    if front {
        q.push_front(tid);
    } else {
        q.push_back(tid);
    }
}

/// next task to run (round robin)
pub fn pick_next(_exclude: Option<usize>) -> Option<usize> {
    READY.lock().pop_front()
}

fn load_cr3(cr3: x86_64::PhysAddr) {
    unsafe { asm!("mov cr3, {}", in(reg) cr3.as_u64(), options(nostack)) };
}

pub fn set_tss_rsp0(top: VirtAddr) {
    let addr = gdt::tss_addr();
    unsafe {
        let tss = &mut *(addr as *mut x86_64::structures::tss::TaskStateSegment);
        tss.privilege_stack_table[0] = top;
    }
}

/// called from the trap asm. returns the TrapFrame pointer to iretq through
/// make `tid` the running task: address space, TSS.RSP0, saved frame
/// returns the kernel RSP to continue from
pub unsafe fn resume(tid: usize) -> u64 {
    let (cr3, rsp, ktop) = task::with_tasks(|ts| {
        let t = ts
            .iter_mut()
            .find(|t| t.id == tid)
            .expect("resumed task vanished");
        t.state = TaskState::Running;
        (t.cr3, t.saved_rsp, t.kstack_top.as_u64())
    });
    set_current(Some(tid));
    load_cr3(cr3);
    set_tss_rsp0(VirtAddr::new(ktop));
    rsp
}

#[no_mangle]
pub unsafe extern "sysv64" fn handle_trap(
    frame_ptr: *mut TrapFrame,
    vector: u64,
) -> *mut TrapFrame {
    match vector {
        trap::VECTOR_TIMER => {
            unsafe { PICS.lock().notify_end_of_interrupt(interrupts::TIMER_IRQ) };
            interrupts::bump_tick();
            frame_ptr
        }
        trap::VECTOR_SYSCALL => syscall::dispatch(frame_ptr),
        _ => frame_ptr,
    }
}

/// nothing to run
pub fn park_idle() -> ! {
    kprintln!("[redoubt] no runnable tasks; idle");
    loop {
        x86_64::instructions::hlt();
    }
}

/// first entry from kernel_main, never returns
pub fn kickoff() -> ! {
    match pick_next(None) {
        Some(tid) => {
            unsafe {
                let rsp = resume(tid);
                asm!(
                    "mov rsp, {rsp}",
                    "pop r15", "pop r14", "pop r13", "pop r12",
                    "pop r11", "pop r10", "pop r9", "pop r8",
                    "pop rdi", "pop rsi", "pop rbp", "pop rbx",
                    "pop rdx", "pop rcx", "pop rax",
                    "iretq",
                    rsp = in(reg) rsp,
                    options(noreturn)
                );
            }
        }
        None => park_idle(),
    }
}
