//! polling nvme driver: one controller, namespace 1, one io queue pair.
//!
//! like the ata driver this is dumb on purpose: no interrupts (INTx is
//! off and no MSI is set up), i just poll the completion queue phase bit with
//! tsc timeouts,
//! and there's a single 4 KiB bounce buffer for data. all of it runs with
//! interrupts off inside syscalls.
//!
//! only `block.rs` gets the raw namespace from here. `block.rs` never gives
//! the whole namespace to userspace, it only shows one gpt partition with
//! the redoubt type.

use core::ptr::{read_volatile, write_volatile};

use spin::Mutex;
use x86_64::PhysAddr;

use crate::kprintln;
use crate::lapic::{deadline_after_us, deadline_passed};
use crate::paging::phys_to_virt;

const REG_CAP: u64 = 0x00;
const REG_CC: u64 = 0x14;
const REG_CSTS: u64 = 0x1C;
const REG_AQA: u64 = 0x24;
const REG_ASQ: u64 = 0x28;
const REG_ACQ: u64 = 0x30;

const CC_EN: u32 = 1;
const CSTS_RDY: u32 = 1;
const CSTS_CFS: u32 = 1 << 1;

const OP_ADMIN_CREATE_SQ: u8 = 0x01;
const OP_ADMIN_CREATE_CQ: u8 = 0x05;
const OP_ADMIN_IDENTIFY: u8 = 0x06;
const OP_FLUSH: u8 = 0x00;
const OP_WRITE: u8 = 0x01;
const OP_READ: u8 = 0x02;

/// entries per queue (also limited by CAP.MQES)
const QDEPTH: u16 = 16;
/// timeout per command
const CMD_TIMEOUT_US: u64 = 5_000_000;
/// sectors per command: one bounce page of 512 byte blocks
const CHUNK: u16 = 8; // todo: prp lists

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NvmeError {
    NoController,
    Timeout,
    Status(u16),
    Unsupported,
    OutOfMemory,
    BadArgs,
}

struct Queue {
    qid: u16,
    size: u16,
    sq: u64, // kernel VA of the submission ring
    sq_phys: u64,
    cq: u64, // kernel VA of the completion ring
    cq_phys: u64,
    sq_tail: u16,
    cq_head: u16,
    phase: bool,
}

impl Queue {
    fn new(qid: u16, size: u16) -> Result<Queue, NvmeError> {
        let sq_phys = alloc_zeroed_page()?;
        let cq_phys = alloc_zeroed_page()?;
        Ok(Queue {
            qid,
            size,
            sq: phys_to_virt(PhysAddr::new(sq_phys)).as_u64(),
            sq_phys,
            cq: phys_to_virt(PhysAddr::new(cq_phys)).as_u64(),
            cq_phys,
            sq_tail: 0,
            cq_head: 0,
            phase: true,
        })
    }
}

fn alloc_zeroed_page() -> Result<u64, NvmeError> {
    let p = crate::frame::alloc_frames(1).ok_or(NvmeError::OutOfMemory)?;
    unsafe { core::ptr::write_bytes(phys_to_virt(p).as_mut_ptr::<u8>(), 0, 4096) };
    Ok(p.as_u64())
}

pub struct Controller {
    regs: u64,
    doorbell_stride: u64,
    admin: Queue,
    io: Option<Queue>,
    next_cid: u16,
    buf: u64,
    buf_phys: u64,
    /// namespace 1 size in 512 byte sectors
    pub sectors: u64,
}

// the raw pointers in here only get touched while holding the driver mutex
unsafe impl Send for Controller {}

#[derive(Default, Clone, Copy)]
struct Command {
    opcode: u8,
    nsid: u32,
    prp1: u64,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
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
    fn w64(&self, off: u64, v: u64) {
        self.w32(off, v as u32);
        self.w32(off + 4, (v >> 32) as u32);
    }

    fn wait_ready(&self, want: bool, timeout_us: u64) -> Result<(), NvmeError> {
        let deadline = deadline_after_us(timeout_us);
        loop {
            let csts = self.r32(REG_CSTS);
            if csts & CSTS_CFS != 0 && want {
                return Err(NvmeError::Status(0xffff));
            }
            if (csts & CSTS_RDY != 0) == want {
                return Ok(());
            }
            if deadline_passed(deadline) {
                return Err(NvmeError::Timeout);
            }
            core::hint::spin_loop();
        }
    }

    /// submit `cmd` on the admin (`io == false`) or io queue and wait for
    /// its completion. returns completion dword 0
    fn exec(&mut self, io: bool, cmd: Command) -> Result<u32, NvmeError> {
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        let stride = self.doorbell_stride;
        let regs = self.regs;
        let q = if io {
            self.io.as_mut().ok_or(NvmeError::NoController)?
        } else {
            &mut self.admin
        };

        let mut sqe = [0u32; 16];
        sqe[0] = cmd.opcode as u32 | (cid as u32) << 16;
        sqe[1] = cmd.nsid;
        sqe[6] = cmd.prp1 as u32;
        sqe[7] = (cmd.prp1 >> 32) as u32;
        sqe[10] = cmd.cdw10;
        sqe[11] = cmd.cdw11;
        sqe[12] = cmd.cdw12;
        let slot = (q.sq + q.sq_tail as u64 * 64) as *mut u32;
        for (i, dw) in sqe.iter().enumerate() {
            unsafe { write_volatile(slot.add(i), *dw) };
        }
        q.sq_tail = (q.sq_tail + 1) % q.size;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let sq_doorbell = regs + 0x1000 + (2 * q.qid as u64) * stride;
        unsafe { write_volatile(sq_doorbell as *mut u32, q.sq_tail as u32) };

        let deadline = deadline_after_us(CMD_TIMEOUT_US);
        let cqe = (q.cq + q.cq_head as u64 * 16) as *const u32;
        loop {
            let dw3 = unsafe { read_volatile(cqe.add(3)) };
            if (dw3 >> 16 & 1 != 0) == q.phase {
                let dw0 = unsafe { read_volatile(cqe) };
                let status = (dw3 >> 17) as u16 & 0x7fff;
                q.cq_head += 1;
                if q.cq_head == q.size {
                    q.cq_head = 0;
                    q.phase = !q.phase;
                }
                let cq_doorbell = regs + 0x1000 + (2 * q.qid as u64 + 1) * stride;
                unsafe { write_volatile(cq_doorbell as *mut u32, q.cq_head as u32) };
                if (dw3 & 0xffff) as u16 != cid {
                    return Err(NvmeError::Status(0xfffe));
                }
                return if status == 0 {
                    Ok(dw0)
                } else {
                    Err(NvmeError::Status(status))
                };
            }
            if deadline_passed(deadline) {
                return Err(NvmeError::Timeout);
            }
            core::hint::spin_loop();
        }
    }

    fn bring_up(regs: u64) -> Result<Controller, NvmeError> {
        let mut c = Controller {
            regs,
            doorbell_stride: 4,
            admin: Queue::new(0, 2)?,
            io: None,
            next_cid: 0,
            buf: 0,
            buf_phys: 0,
            sectors: 0,
        };
        let cap = c.r64(REG_CAP);
        // MQES is "entries - 1" in 16 bits, 0xFFFF (65536 entries) is common
        // on real drives. widen it before adding 1
        let mqes = (cap & 0xffff) as u32 + 1;
        c.doorbell_stride = 4 << ((cap >> 32) & 0xf);
        let timeout_us = (((cap >> 24) & 0xff).max(1)) * 500_000;
        if cap >> 37 & 1 == 0 || (cap >> 48) & 0xf != 0 || c.doorbell_stride > 0x1000 {
            // no nvm command set, no 4 KiB pages, or doorbells
            // past the 16 KiB register window mapped in init()
            return Err(NvmeError::Unsupported);
        }
        let qsize = (QDEPTH as u32).min(mqes) as u16;
        c.admin.size = qsize;

        // reset: the firmware's own driver left the controller running
        let cc = c.r32(REG_CC);
        if cc & CC_EN != 0 {
            c.w32(REG_CC, cc & !CC_EN);
        }
        c.wait_ready(false, timeout_us)?;

        c.w32(REG_AQA, ((qsize as u32 - 1) << 16) | (qsize as u32 - 1));
        c.w64(REG_ASQ, c.admin.sq_phys);
        c.w64(REG_ACQ, c.admin.cq_phys);
        // IOCQES=16B (2^4), IOSQES=64B (2^6), MPS=4KiB, nvm command set
        c.w32(REG_CC, (4 << 20) | (6 << 16) | CC_EN);
        c.wait_ready(true, timeout_us)?;

        c.buf_phys = alloc_zeroed_page()?;
        c.buf = phys_to_virt(PhysAddr::new(c.buf_phys)).as_u64();

        // identify namespace 1: size and lba format
        c.exec(
            false,
            Command {
                opcode: OP_ADMIN_IDENTIFY,
                nsid: 1,
                prp1: c.buf_phys,
                cdw10: 0, // CNS 0: namespace
                ..Command::default()
            },
        )?;
        let id = unsafe { core::slice::from_raw_parts(c.buf as *const u8, 4096) };
        let nsze = u64::from_le_bytes(id[0..8].try_into().unwrap());
        let flbas = (id[26] & 0x0f) as usize;
        let lbaf = u32::from_le_bytes(id[128 + 4 * flbas..132 + 4 * flbas].try_into().unwrap());
        let lbads = (lbaf >> 16) & 0xff;
        if lbads != 9 {
            kprintln!(
                "[redoubt] nvme: namespace uses {}-byte blocks; only 512 supported",
                1u64 << lbads
            );
            return Err(NvmeError::Unsupported);
        }
        c.sectors = nsze;

        // one io queue pair, polled (interrupts off on the CQ)
        let io = Queue::new(1, qsize)?;
        let (cq_phys, sq_phys) = (io.cq_phys, io.sq_phys);
        let size_qid = ((qsize as u32 - 1) << 16) | 1;
        c.exec(
            false,
            Command {
                opcode: OP_ADMIN_CREATE_CQ,
                prp1: cq_phys,
                cdw10: size_qid,
                cdw11: 1, // physically contiguous, no interrupts
                ..Command::default()
            },
        )?;
        c.exec(
            false,
            Command {
                opcode: OP_ADMIN_CREATE_SQ,
                prp1: sq_phys,
                cdw10: size_qid,
                cdw11: (1 << 16) | 1, // CQ 1, physically contiguous
                ..Command::default()
            },
        )?;
        c.io = Some(io);
        Ok(c)
    }

    fn rw(&mut self, write: bool, lba: u64, count: u16) -> Result<(), NvmeError> {
        self.exec(
            true,
            Command {
                opcode: if write { OP_WRITE } else { OP_READ },
                nsid: 1,
                prp1: self.buf_phys,
                cdw10: lba as u32,
                cdw11: (lba >> 32) as u32,
                cdw12: count as u32 - 1,
            },
        )
        .map(|_| ())
    }

    pub fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), NvmeError> {
        check(self.sectors, lba, count, buf.len())?;
        let mut done = 0u16;
        while done < count {
            let n = (count - done).min(CHUNK);
            self.rw(false, lba + done as u64, n)?;
            let bytes = n as usize * 512;
            let src = unsafe { core::slice::from_raw_parts(self.buf as *const u8, bytes) };
            let off = done as usize * 512;
            buf[off..off + bytes].copy_from_slice(src);
            done += n;
        }
        Ok(())
    }

    pub fn write(&mut self, lba: u64, count: u16, buf: &[u8]) -> Result<(), NvmeError> {
        check(self.sectors, lba, count, buf.len())?;
        let mut done = 0u16;
        while done < count {
            let n = (count - done).min(CHUNK);
            let bytes = n as usize * 512;
            let off = done as usize * 512;
            let dst = unsafe { core::slice::from_raw_parts_mut(self.buf as *mut u8, bytes) };
            dst.copy_from_slice(&buf[off..off + bytes]);
            self.rw(true, lba + done as u64, n)?;
            done += n;
        }
        // same as the ata path: data is actually on the disk when this returns
        self.exec(
            true,
            Command {
                opcode: OP_FLUSH,
                nsid: 1,
                ..Command::default()
            },
        )
        .map(|_| ())
    }
}

fn check(sectors: u64, lba: u64, count: u16, len: usize) -> Result<(), NvmeError> {
    let end = lba.checked_add(count as u64).ok_or(NvmeError::BadArgs)?;
    if count == 0 || end > sectors || len < count as usize * 512 {
        return Err(NvmeError::BadArgs);
    }
    Ok(())
}

pub static CONTROLLER: Mutex<Option<Controller>> = Mutex::new(None);

/// find the first nvme controller and set it up. has to run at boot, before
/// any address space exists (it maps the register BAR).
pub fn init() -> bool {
    // class 01 (storage), subclass 08 (NVM), prog-if 02 (NVMe)
    let Some(f) = crate::pci::find_class(0x01, 0x08, 0x02) else {
        return false;
    };
    let Some(bar) = crate::pci::memory_bar(f, 0) else {
        kprintln!("[redoubt] nvme: controller without a memory BAR");
        return false;
    };
    crate::pci::enable_mmio_dma(f);
    // 16 KiB covers the registers plus the doorbells for queues 0 and 1 at any
    // doorbell stride up to 4 KiB (bring_up refuses bigger strides)
    let Some(regs) = crate::paging::map_mmio(bar, 0x4000) else {
        kprintln!("[redoubt] nvme: cannot map registers");
        return false;
    };
    match Controller::bring_up(regs.as_u64()) {
        Ok(c) => {
            kprintln!(
                "[redoubt] nvme {:02x}:{:02x}.{}: namespace 1, {} MiB",
                f.bus,
                f.dev,
                f.func,
                c.sectors / 2048
            );
            *CONTROLLER.lock() = Some(c);
            true
        }
        Err(e) => {
            kprintln!("[redoubt] nvme: controller init failed: {e:?}");
            false
        }
    }
}
