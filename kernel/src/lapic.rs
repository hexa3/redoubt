//! local apic timer, the scheduler tick on real hardware.
//!
//! the old 8254 pit is turned off on a lot of newer intel machines. the
//! local apic timer is on every x86_64 cpu.

use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::kprintln;

const IA32_APIC_BASE: u32 = 0x1B;
const APIC_ENABLE: u64 = 1 << 11;
const X2APIC_ENABLE: u64 = 1 << 10;

const REG_TPR: u32 = 0x80;
const REG_EOI: u32 = 0xB0;
const REG_SVR: u32 = 0xF0;
const REG_LVT_TIMER: u32 = 0x320;
const REG_TIMER_INIT: u32 = 0x380;
const REG_TIMER_CUR: u32 = 0x390;
const REG_TIMER_DIV: u32 = 0x3E0;

const LVT_MASKED: u32 = 1 << 16;
const LVT_PERIODIC: u32 = 1 << 17;
/// divide by 16 value for REG_TIMER_DIV
const DIV_16: u32 = 0b0011;

pub const SPURIOUS_VECTOR: u8 = 0xFF;

const MODE_NONE: u8 = 0;
const MODE_XAPIC: u8 = 1;
const MODE_X2APIC: u8 = 2;

static MODE: AtomicU8 = AtomicU8::new(MODE_NONE);
static XAPIC_VIRT: AtomicU64 = AtomicU64::new(0);

fn cpuid(leaf: u32, sub: u32) -> core::arch::x86_64::CpuidResult {
    core::arch::x86_64::__cpuid_count(leaf, sub)
}

fn read(reg: u32) -> u32 {
    match MODE.load(Ordering::Relaxed) {
        MODE_X2APIC => unsafe { crate::rdmsr(0x800 + (reg >> 4)) as u32 },
        MODE_XAPIC => unsafe {
            core::ptr::read_volatile(
                (XAPIC_VIRT.load(Ordering::Relaxed) + reg as u64) as *const u32,
            )
        },
        _ => 0,
    }
}

fn write(reg: u32, val: u32) {
    match MODE.load(Ordering::Relaxed) {
        MODE_X2APIC => unsafe { crate::wrmsr(0x800 + (reg >> 4), val as u64) },
        MODE_XAPIC => unsafe {
            core::ptr::write_volatile(
                (XAPIC_VIRT.load(Ordering::Relaxed) + reg as u64) as *mut u32,
                val,
            )
        },
        _ => {}
    }
}

pub fn eoi() {
    write(REG_EOI, 0);
}

/// turn on the local apic and start a periodic timer at `hz` on `vector`
/// returns false if there's no apic
pub fn init(vector: u8, hz: u32) -> bool {
    let l1 = cpuid(1, 0);
    if l1.edx & (1 << 9) == 0 {
        return false;
    }
    let base = unsafe { crate::rdmsr(IA32_APIC_BASE) };
    if base & X2APIC_ENABLE != 0 {
        // firmware left it in x2apic mode, the xapic mmio is off then
        MODE.store(MODE_X2APIC, Ordering::Relaxed);
    } else {
        if base & APIC_ENABLE == 0 {
            unsafe { crate::wrmsr(IA32_APIC_BASE, base | APIC_ENABLE) };
        }
        let phys = base & 0x000f_ffff_ffff_f000;
        let Some(virt) = crate::paging::map_mmio(phys, 4096) else {
            return false;
        };
        XAPIC_VIRT.store(virt.as_u64(), Ordering::Relaxed);
        MODE.store(MODE_XAPIC, Ordering::Relaxed);
    }

    // turn it on with our spurious vector, accept every priority
    write(REG_SVR, 0x100 | SPURIOUS_VECTOR as u32);
    write(REG_TPR, 0);

    // todo calibrate this. qemu runs the apic timer at 1 GHz
    let apic_hz: u64 = 1_000_000_000;
    kprintln!(
        "[redoubt] lapic: {} mode",
        if MODE.load(Ordering::Relaxed) == MODE_X2APIC {
            "x2apic"
        } else {
            "xapic"
        }
    );

    let initial = (apic_hz / 16 / hz as u64).clamp(1, u32::MAX as u64) as u32;
    write(REG_TIMER_DIV, DIV_16);
    write(REG_LVT_TIMER, vector as u32 | LVT_PERIODIC);
    write(REG_TIMER_INIT, initial);
    true
}
