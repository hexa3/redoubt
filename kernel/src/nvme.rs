//! nvme driver (only finds the controller so far)

use x86_64::PhysAddr;

use crate::kprintln;
use crate::paging::phys_to_virt;

const REG_CAP: u64 = 0x00;
const REG_VS: u64 = 0x08;

pub fn init() -> bool {
    // class 01 (storage), subclass 08 (NVM), prog-if 02 (NVMe)
    let Some(f) = crate::pci::find_class(0x01, 0x08, 0x02) else {
        return false;
    };
    let Some(bar) = crate::pci::memory_bar(f, 0) else {
        return false;
    };
    crate::pci::enable_mmio_dma(f);
    let regs = phys_to_virt(PhysAddr::new(bar)).as_u64();
    let cap = unsafe { core::ptr::read_volatile((regs + REG_CAP) as *const u64) };
    let vs = unsafe { core::ptr::read_volatile((regs + REG_VS) as *const u32) };
    kprintln!(
        "[redoubt] nvme {:02x}:{:02x}.{}: version {}.{}, cap {:#x}",
        f.bus,
        f.dev,
        f.func,
        vs >> 16,
        (vs >> 8) & 0xff,
        cap
    );
    true
}
