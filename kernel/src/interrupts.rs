use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

use crate::kprintln;

static IDT: spin::Once<InterruptDescriptorTable> = spin::Once::new();

extern "x86-interrupt" fn divide_error_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #DE divide error at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    loop {}
}

extern "x86-interrupt" fn invalid_opcode_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #UD invalid opcode at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    loop {}
}

extern "x86-interrupt" fn breakpoint_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #BP breakpoint at {:#x} (continuing)",
        frame.instruction_pointer.as_u64()
    );
}

extern "x86-interrupt" fn general_protection_handler(frame: InterruptStackFrame, _code: u64) {
    kprintln!(
        "[redoubt] EXC #GP general protection fault at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    loop {}
}

pub fn init() {
    let idt = IDT.call_once(|| {
        let mut idt = InterruptDescriptorTable::new();
        idt.breakpoint.set_handler_fn(breakpoint_handler);
        idt.divide_error.set_handler_fn(divide_error_handler);
        idt.invalid_opcode.set_handler_fn(invalid_opcode_handler);
        idt.general_protection_fault
            .set_handler_fn(general_protection_handler);
        idt
    });
    idt.load();
}
