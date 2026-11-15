//! tiny acpi table lookup. only enough to find the acpi pm timer, which
//! is what i calibrate the local apic timer against on machines
//! where the old 8254 pit is turned off (lots of newer intel laptops).

use x86_64::PhysAddr;

use crate::paging::phys_to_virt;

fn rd<const N: usize>(phys: u64) -> [u8; N] {
    let mut out = [0u8; N];
    let p = phys_to_virt(PhysAddr::new(phys)).as_ptr::<u8>();
    for (i, b) in out.iter_mut().enumerate() {
        *b = unsafe { core::ptr::read_volatile(p.add(i)) };
    }
    out
}

fn rd_u32(phys: u64) -> u32 {
    u32::from_le_bytes(rd::<4>(phys))
}

fn rd_u64(phys: u64) -> u64 {
    u64::from_le_bytes(rd::<8>(phys))
}

fn checksum_ok(phys: u64, len: usize) -> bool {
    let p = phys_to_virt(PhysAddr::new(phys)).as_ptr::<u8>();
    let mut sum = 0u8;
    for i in 0..len {
        sum = sum.wrapping_add(unsafe { core::ptr::read_volatile(p.add(i)) });
    }
    sum == 0
}

/// physical adress of the first table with signature `sig`
fn find_table(rsdp: u64, sig: &[u8; 4]) -> Option<u64> {
    if &rd::<8>(rsdp) != b"RSD PTR " || !checksum_ok(rsdp, 20) {
        return None;
    }
    let revision = rd::<1>(rsdp + 15)[0];
    // acpi 2.0+: use the xsdt (64 bit entries), otherwise the rsdt (32 bit)
    let (root, entry_size) = if revision >= 2 && rd_u64(rsdp + 24) != 0 {
        (rd_u64(rsdp + 24), 8u64)
    } else {
        (rd_u32(rsdp + 16) as u64, 4u64)
    };
    if root == 0 {
        return None;
    }
    let len = rd_u32(root + 4) as u64;
    if !(36..=1 << 20).contains(&len) || !checksum_ok(root, len as usize) {
        return None;
    }
    let count = (len - 36) / entry_size;
    for i in 0..count {
        let at = root + 36 + i * entry_size;
        let table = if entry_size == 8 {
            rd_u64(at)
        } else {
            rd_u32(at) as u64
        };
        if table != 0 && &rd::<4>(table) == sig {
            return Some(table);
        }
    }
    None
}

/// the acpi pm timer: a 3.579545 MHz counter that just runs, in io space
#[derive(Clone, Copy)]
pub struct PmTimer {
    pub port: u16,
    /// counter width mask (24 or 32 bits)
    pub mask: u32,
}

pub const PM_TIMER_HZ: u64 = 3_579_545;

pub fn pm_timer(rsdp: Option<u64>) -> Option<PmTimer> {
    let fadt = find_table(rsdp?, b"FACP")?;
    let len = rd_u32(fadt + 4) as u64;
    // fadt flags bit 8: TMR_VAL_EXT (32 bit counter)
    let flags = if len >= 116 { rd_u32(fadt + 112) } else { 0 };
    let mask = if flags & (1 << 8) != 0 {
        u32::MAX
    } else {
        0x00ff_ffff
    };
    // X_PM_TMR_BLK (generic address struct at 208) if it points to an io
    // port, otherwise the old PM_TMR_BLK at offset 76.
    let mut port = 0u64;
    if len >= 220 && rd::<1>(fadt + 208)[0] == 1 {
        port = rd_u64(fadt + 212);
    }
    if port == 0 {
        port = rd_u32(fadt + 76) as u64;
    }
    if port == 0 || port > 0xffff {
        return None;
    }
    Some(PmTimer {
        port: port as u16,
        mask,
    })
}

impl PmTimer {
    pub fn read(&self) -> u32 {
        let v: u32 = unsafe { x86_64::instructions::port::Port::new(self.port).read() };
        v & self.mask
    }
}
