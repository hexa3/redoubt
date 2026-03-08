use x86_64::registers::segmentation::{Segment, CS};
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable};

static mut GDT: GlobalDescriptorTable = GlobalDescriptorTable::new();

pub fn init() {
    let gdt = unsafe { &mut *(&raw mut GDT) };
    let kcode = gdt.append(Descriptor::kernel_code_segment());
    let _kdata = gdt.append(Descriptor::kernel_data_segment());
    gdt.load();
    unsafe { CS::set_reg(kcode) };
    crate::kprintln!("cs={:?} ss={:?}", CS::get_reg(), x86_64::registers::segmentation::SS::get_reg());
}
