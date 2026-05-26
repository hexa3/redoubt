use crate::kprintln;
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
    frame_ptr
}
