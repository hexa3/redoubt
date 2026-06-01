use core::arch::asm;

use x86_64::{PhysAddr, VirtAddr};

use crate::gdt;
use crate::interrupts::{self, PICS};
use crate::kprintln;
use crate::syscall;
use crate::trap;
use crate::trap::TrapFrame;

pub fn set_tss_rsp0(top: VirtAddr) {
    let addr = gdt::tss_addr();
    unsafe {
        let tss = &mut *(addr as *mut x86_64::structures::tss::TaskStateSegment);
        tss.privilege_stack_table[0] = top;
    }
}

/// called from the trap asm. returns the TrapFrame pointer to iretq through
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

/// jump into user mode. never comes back
pub fn kickoff(cr3: PhysAddr, rsp: u64, ktop: VirtAddr) -> ! {
    set_tss_rsp0(ktop);
    unsafe {
        asm!("mov cr3, {}", in(reg) cr3.as_u64(), options(nostack));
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
