use core::arch::asm;

use x86_64::{PhysAddr, VirtAddr};

use crate::gdt;
use crate::interrupts::{self, PICS};
use crate::kprintln;
use crate::syscall;
use crate::trap;
use crate::trap::TrapFrame;

// kernel stack for when the cpu comes back from user mode
static mut KSTACK: [u8; 32 * 1024] = [0; 32 * 1024];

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
pub fn kickoff(cr3: PhysAddr, entry: u64) -> ! {
    let sel = gdt::selectors();
    let user_cs = (sel.user_code.0 | 3) as u64;
    let user_ss = (sel.user_data.0 | 3) as u64;
    let top = VirtAddr::new(&raw const KSTACK as u64 + 32 * 1024);
    set_tss_rsp0(top);
    let frame = TrapFrame::new_user(entry, 0x7f00_0000, user_cs, user_ss);
    let rsp = top.as_u64() - core::mem::size_of::<TrapFrame>() as u64;
    unsafe {
        (rsp as *mut TrapFrame).write(frame);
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
