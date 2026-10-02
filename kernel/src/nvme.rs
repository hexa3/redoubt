//! nvme driver: one controller, polling.

use core::ptr::{read_volatile, write_volatile};

use x86_64::PhysAddr;

use crate::kprintln;
use crate::paging::phys_to_virt;

const REG_CAP: u64 = 0x00;
const REG_CC: u64 = 0x14;
const REG_CSTS: u64 = 0x1C;

const CC_EN: u32 = 1;
const CSTS_RDY: u32 = 1;
const CSTS_CFS: u32 = 1 << 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NvmeError {
    Status(u16),
    Unsupported,
}

pub struct Controller {
    regs: u64,
    doorbell_stride: u64,
}

impl Controller {
    fn r32(&self, off: u64) -> u32 {
        unsafe { read_volatile((self.regs + off) as *const u32) }
    }
    fn w32(&self, off: u64, v: u32) {
        unsafe { write_volatile((self.regs + off) as *mut u32, v) }
    }
    fn r64(&self, off: u64) -> u64 {
        self.r32(off) as u64 | (self.r32(off + 4) as u64) << 32
    }

    fn wait_ready(&self, want: bool) -> Result<(), NvmeError> {
        loop {
            let csts = self.r32(REG_CSTS);
            if csts & CSTS_CFS != 0 && want {
                return Err(NvmeError::Status(0xffff));
            }
            if (csts & CSTS_RDY != 0) == want {
                return Ok(());
            }
            core::hint::spin_loop();
        }
    }

    fn bring_up(regs: u64) -> Result<Controller, NvmeError> {
        let mut c = Controller {
            regs,
            doorbell_stride: 4,
        };
        let cap = c.r64(REG_CAP);
        c.doorbell_stride = 4 << ((cap >> 32) & 0xf);
        if cap >> 37 & 1 == 0 || (cap >> 48) & 0xf != 0 {
            // no nvm command set, or no 4 KiB pages
            return Err(NvmeError::Unsupported);
        }

        // reset: the firmware's own driver left the controller running
        let cc = c.r32(REG_CC);
        if cc & CC_EN != 0 {
            c.w32(REG_CC, cc & !CC_EN);
        }

        // IOCQES=16B (2^4), IOSQES=64B (2^6), MPS=4KiB, nvm command set
        c.w32(REG_CC, (4 << 20) | (6 << 16) | CC_EN);
        c.wait_ready(true)?;
        Ok(c)
    }
}

pub fn init() -> bool {
    // class 01 (storage), subclass 08 (NVM), prog-if 02 (NVMe)
    let Some(f) = crate::pci::find_class(0x01, 0x08, 0x02) else {
        return false;
    };
    let Some(bar) = crate::pci::memory_bar(f, 0) else {
        return false;
    };
    crate::pci::enable_mmio_dma(f);
    let regs = phys_to_virt(PhysAddr::new(bar));
    match Controller::bring_up(regs.as_u64()) {
        Ok(_) => {
            kprintln!("[redoubt] nvme {:02x}:{:02x}.{}: controller enabled", f.bus, f.dev, f.func);
            true
        }
        Err(e) => {
            kprintln!("[redoubt] nvme: controller init failed: {e:?}");
            false
        }
    }
}
