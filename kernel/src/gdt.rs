use x86_64::instructions::tables::load_tss;
use x86_64::registers::segmentation::{Segment, CS, DS, ES, FS, GS, SS};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable};
use x86_64::structures::tss::TaskStateSegment;

static mut GDT: GlobalDescriptorTable = GlobalDescriptorTable::new();
static mut TSS: TaskStateSegment = TaskStateSegment::new();

pub fn init() {
    let tss = unsafe { &*(&raw const TSS) };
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
