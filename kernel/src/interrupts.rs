use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use pic8259::ChainedPics;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame, PageFaultErrorCode};

use crate::{gdt, kprintln};

pub const PIC_1_OFFSET: u8 = 32;
pub const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;

pub static PICS: spin::Mutex<ChainedPics> =
    spin::Mutex::new(unsafe { ChainedPics::new(PIC_1_OFFSET, PIC_2_OFFSET) });

pub const TIMER_IRQ: u8 = PIC_1_OFFSET; // vector 32
pub const KEYBOARD_IRQ: u8 = PIC_1_OFFSET + 1; // vector 33

pub static TICKS: AtomicU64 = AtomicU64::new(0);

/// scheduler tick rate, no matter wich timer does it
pub const TICK_HZ: u32 = 100;

/// true when the local apic timer runs the tick (then the 8259 pic is
/// all masked and the keyboard gets polled every tick instead of IRQ1).
static APIC_TICK: AtomicBool = AtomicBool::new(false);

pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn bump_tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

static IDT: spin::Once<InterruptDescriptorTable> = spin::Once::new();

extern "x86-interrupt" fn divide_error_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #DE divide error at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn invalid_opcode_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #UD invalid opcode at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn breakpoint_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #BP breakpoint at {:#x} (continuing)",
        frame.instruction_pointer.as_u64()
    );
}

extern "x86-interrupt" fn overflow_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #OF overflow at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn bound_range_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #BR bound range at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn device_not_available_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #NM device not available at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn double_fault_handler(frame: InterruptStackFrame, _error_code: u64) -> ! {
    kprintln!(
        "[redoubt] FATAL double fault at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault()
}

extern "x86-interrupt" fn invalid_tss_handler(frame: InterruptStackFrame, code: u64) {
    kprintln!(
        "[redoubt] EXC #TS invalid TSS ({code:#x}) at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn segment_not_present_handler(frame: InterruptStackFrame, code: u64) {
    kprintln!(
        "[redoubt] EXC #NP segment not present ({code:#x}) at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn stack_segment_handler(frame: InterruptStackFrame, code: u64) {
    kprintln!(
        "[redoubt] EXC #SS stack segment ({code:#x}) at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn general_protection_handler(frame: InterruptStackFrame, code: u64) {
    kprintln!(
        "[redoubt] EXC #GP general protection fault (code={code:#x}) at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn page_fault_handler(
    frame: InterruptStackFrame,
    error_code: PageFaultErrorCode,
) {
    let cr2 = x86_64::registers::control::Cr2::read()
        .map(|a| a.as_u64())
        .unwrap_or(0);
    kprintln!(
        "[redoubt] EXC #PF page fault addr={cr2:#x} err={error_code:?} ip={:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn x87_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #MF x87 fault at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn alignment_handler(frame: InterruptStackFrame, code: u64) {
    kprintln!(
        "[redoubt] EXC #AC alignment ({code:#x}) at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn machine_check_handler(frame: InterruptStackFrame) -> ! {
    panic!("machine check at {:#x}", frame.instruction_pointer.as_u64());
}

extern "x86-interrupt" fn simd_fp_handler(frame: InterruptStackFrame) {
    kprintln!(
        "[redoubt] EXC #XM SIMD FP at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn security_handler(frame: InterruptStackFrame, code: u64) {
    kprintln!(
        "[redoubt] EXC #CP security ({code:#x}) at {:#x}",
        frame.instruction_pointer.as_u64()
    );
    halt_on_fault();
}

extern "x86-interrupt" fn spurious_irq7(_frame: InterruptStackFrame) {
    unsafe { PICS.lock().notify_end_of_interrupt(PIC_1_OFFSET + 7) };
}

extern "x86-interrupt" fn spurious_irq15(_frame: InterruptStackFrame) {
    unsafe { PICS.lock().notify_end_of_interrupt(PIC_2_OFFSET + 7) };
}

/// ps/2 keyboard: read the scancode from port 0x60 and give it to the
/// keyboard decoder. interrupts are already off here (that's how my kernel works).
extern "x86-interrupt" fn keyboard_handler(_frame: InterruptStackFrame) {
    let sc = crate::serial::port_in(0x60);
    crate::input::on_scancode(sc);
    unsafe { PICS.lock().notify_end_of_interrupt(KEYBOARD_IRQ) };
}

/// local apic spurious interrupts don't need an EOI
extern "x86-interrupt" fn apic_spurious(_frame: InterruptStackFrame) {}

/// ack the timer interrupt on whichever chip sent it
pub fn timer_eoi() {
    if APIC_TICK.load(Ordering::Relaxed) {
        crate::lapic::eoi();
    } else {
        unsafe { PICS.lock().notify_end_of_interrupt(TIMER_IRQ) };
    }
}

/// stuff to do every tick besides scheduling. in apic mode no old IRQ goes
/// (IRQ1 would need the io apic), empty the i8042 buffer here.
pub fn on_tick() {
    if !APIC_TICK.load(Ordering::Relaxed) {
        return;
    }
    // with a limit, a stuck controller can't freeze the tick
    for _ in 0..32 {
        let status = crate::serial::port_in(0x64);
        if status & 0x01 == 0 {
            break;
        }
        let byte = crate::serial::port_in(0x60);
        // bit 5: byte came from the aux (mouse/touchpad) port, drop it
        if status & 0x20 == 0 {
            crate::input::on_scancode(byte);
        }
    }
}

fn halt_on_fault() -> ! {
    loop {
        x86_64::instructions::hlt();
    }
}

fn pit_init(hz: u32) {
    use crate::serial::port_out;
    let divisor: u16 = (1_193_182 / hz as u32) as u16;
    port_out(0x43, 0x36); // ch0, lo/hi, mode 3
    port_out(0x40, (divisor & 0xff) as u8);
    port_out(0x40, (divisor >> 8) as u8);
}

/// `rsdp` is the acpi root pointer from the bootloader, used to find a
/// clock to calibrate the local apic timer against.
pub fn init(rsdp: Option<u64>) {
    let idt = IDT.call_once(|| {
        let mut idt = InterruptDescriptorTable::new();
        idt.divide_error.set_handler_fn(divide_error_handler);
        idt.invalid_opcode.set_handler_fn(invalid_opcode_handler);
        idt.breakpoint.set_handler_fn(breakpoint_handler);
        idt.overflow.set_handler_fn(overflow_handler);
        idt.bound_range_exceeded.set_handler_fn(bound_range_handler);
        idt.device_not_available
            .set_handler_fn(device_not_available_handler);
        unsafe {
            idt.double_fault
                .set_handler_fn(double_fault_handler)
                .set_stack_index(gdt::DOUBLE_FAULT_IST as u16);
        }
        idt.invalid_tss.set_handler_fn(invalid_tss_handler);
        idt.segment_not_present
            .set_handler_fn(segment_not_present_handler);
        idt.stack_segment_fault
            .set_handler_fn(stack_segment_handler);
        idt.general_protection_fault
            .set_handler_fn(general_protection_handler);
        idt.page_fault.set_handler_fn(page_fault_handler);
        idt.x87_floating_point.set_handler_fn(x87_handler);
        idt.alignment_check.set_handler_fn(alignment_handler);
        idt.machine_check.set_handler_fn(machine_check_handler);
        idt.simd_floating_point.set_handler_fn(simd_fp_handler);
        idt.security_exception.set_handler_fn(security_handler);
        // a fault in ring 3 just kills that task
        // my own stubs fix up the frame (including error code
        // exceptions) before going into the scheduler's fault path. kernel
        // faults go the same way but halt after printing.
        unsafe {
            idt.divide_error
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(0)));
            idt.breakpoint
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(3)));
            idt.overflow
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(4)));
            idt.bound_range_exceeded
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(5)));
            idt.invalid_opcode
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(6)));
            idt.device_not_available
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(7)));
            idt.invalid_tss
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(10)));
            idt.segment_not_present
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(11)));
            idt.stack_segment_fault
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(12)));
            idt.general_protection_fault
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(13)));
            idt.page_fault
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(14)));
            idt.x87_floating_point
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(16)));
            idt.alignment_check
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(17)));
            idt.simd_floating_point
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(19)));
            idt.security_exception
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::fault_stub_addr(21)));
        }
        // timer + syscall go through my own asm stubs that build TrapFrames
        unsafe {
            idt[TIMER_IRQ].set_handler_addr(x86_64::VirtAddr::new(crate::trap::stub_addr_timer()));
            idt[0x80]
                .set_handler_addr(x86_64::VirtAddr::new(crate::trap::stub_addr_syscall()))
                .set_privilege_level(x86_64::PrivilegeLevel::Ring3);
        }
        idt[KEYBOARD_IRQ].set_handler_fn(keyboard_handler);
        idt[PIC_1_OFFSET + 7].set_handler_fn(spurious_irq7);
        idt[PIC_2_OFFSET + 7].set_handler_fn(spurious_irq15);
        idt[crate::lapic::SPURIOUS_VECTOR].set_handler_fn(apic_spurious);
        idt
    });
    idt.load();
    // remap the pics to vectors 32..48 before anything turns on interrupts
    unsafe { PICS.lock().initialize() };
    // use the local apic timer if we can. the 8254 pit is turned off on a lot of
    // newer laptops, and then the scheduler freezes right after boot.
    if crate::lapic::init(rsdp, TIMER_IRQ, TICK_HZ) {
        unsafe { PICS.lock().write_masks(0xff, 0xff) };
        APIC_TICK.store(true, Ordering::Relaxed);
        return;
    }
    kprintln!("[redoubt] no usable local APIC timer; falling back to the PIT");
    // unmask only what i actually handle: pit (0), keyboard (1) and the
    // cascade line (2). everything else stays quiet.
    unsafe { PICS.lock().write_masks(0b1111_1000, 0xff) };
    pit_init(TICK_HZ);
}
