use x86_64::instructions::tables::load_tss;
use x86_64::registers::segmentation::{Segment, CS, DS, ES, FS, GS, SS};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable};
use x86_64::structures::tss::TaskStateSegment;

static mut GDT: GlobalDescriptorTable = GlobalDescriptorTable::new();
static mut TSS: TaskStateSegment = TaskStateSegment::new();

pub const DOUBLE_FAULT_IST: usize = 0;

pub fn init() {
    // stack for the double fault handler
    let df_stack = crate::frame::alloc_frames(8).expect("frames for IST stack");
    let df_top = x86_64::VirtAddr::new(df_stack.as_u64() + 8 * 4096);
    let tss = unsafe { &mut *(&raw mut TSS) };
    tss.interrupt_stack_table[DOUBLE_FAULT_IST] = df_top;
    let gdt = unsafe { &mut *(&raw mut GDT) };
    let kcode = gdt.append(Descriptor::kernel_code_segment());
    let kdata = gdt.append(Descriptor::kernel_data_segment());
    let tss_sel = gdt.append(Descriptor::tss_segment(tss));
    gdt.load();
    unsafe {
        CS::set_reg(kcode);
        DS::set_reg(kdata);
        ES::set_reg(kdata);
        FS::set_reg(kdata);
        GS::set_reg(kdata);
        SS::set_reg(kdata);
        load_tss(tss_sel);
    }
}
