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
    match frame.rax {
        3 => {
            // debug write: rdi = ptr, rsi = len
            let bytes =
                unsafe { core::slice::from_raw_parts(frame.rdi as *const u8, frame.rsi as usize) };
            let text = core::str::from_utf8(bytes).unwrap_or("<binary>\n");
            crate::console::write_str(text);
            frame.rax = 0;
        }
        other => {
            kprintln!("[redoubt] unknown syscall {other:#x}");
            frame.rax = u64::MAX;
        }
    }
    frame_ptr
}
