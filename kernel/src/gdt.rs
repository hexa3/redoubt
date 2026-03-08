use x86_64::registers::segmentation::{Segment, CS, DS, ES, FS, GS, SS};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable};

static mut GDT: GlobalDescriptorTable = GlobalDescriptorTable::new();

pub fn init() {
    let gdt = unsafe { &mut *(&raw mut GDT) };
    let kcode = gdt.append(Descriptor::kernel_code_segment());
    let kdata = gdt.append(Descriptor::kernel_data_segment());
    gdt.load();
    unsafe {
        CS::set_reg(kcode);
        DS::set_reg(kdata);
        ES::set_reg(kdata);
        FS::set_reg(kdata);
        GS::set_reg(kdata);
        SS::set_reg(kdata);
    }
}
