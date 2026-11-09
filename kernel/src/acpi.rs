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
    if &rd::<8>(rsdp) != b"RSD PTR " {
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
    if !(36..=1 << 20).contains(&len) {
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

