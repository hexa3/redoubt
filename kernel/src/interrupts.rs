use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

use crate::kprintln;

static IDT: spin::Once<InterruptDescriptorTable> = spin::Once::new();

extern "x86-interrupt" fn breakpoint_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #BP breakpoint at {:#x} (continuing)",
        frame.instruction_pointer.as_u64()
    );
}

pub fn init() {
    let idt = IDT.call_once(|| {
        let mut idt = InterruptDescriptorTable::new();
        idt.breakpoint.set_handler_fn(breakpoint_handler);
        idt
    });
    idt.load();
}
