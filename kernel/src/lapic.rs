//! local apic timer, the scheduler tick on real hardware.
//!
//! the old 8254 pit is turned off on a lot of newer intel machines. the local
//! apic timer is on every x86_64 cpu. its frequency gets measured against the
//! acpi pm timer if there is one (always 3.579545 MHz, found through the fadt).
//! if not, cpuid leaf 0x15's crystal frequency (on intel the apic timer runs off
//! the crystal clock), and if that's missing too, pit channel 2 polled through
//! port 0x61. the tsc gets calibrated at the same time and is used for
//! `delay_us`/deadlines in the drivers that poll.

use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::acpi::{self, PM_TIMER_HZ};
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
static TSC_HZ: AtomicU64 = AtomicU64::new(0);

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

fn rdtsc() -> u64 {
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// tsc ticks per second (0 if not calibrated)
pub fn tsc_hz() -> u64 {
    TSC_HZ.load(Ordering::Relaxed)
}

/// tsc value `us` microseconds from now. if not calibrated it uses a safe
/// 4 GHz guess.
pub fn deadline_after_us(us: u64) -> u64 {
    let hz = match tsc_hz() {
        0 => 4_000_000_000,
        hz => hz,
    };
    rdtsc().saturating_add(us.saturating_mul(hz) / 1_000_000)
}

pub fn deadline_passed(deadline: u64) -> bool {
    rdtsc() >= deadline
}

/// measure how fast the apic timer and tsc go over ~10ms of a known clock.
/// `wait_10ms` busy waits 10ms and returns false if the clock is dead.
fn measure(wait_10ms: impl FnOnce() -> bool) -> Option<(u64, u64)> {
    write(REG_TIMER_DIV, DIV_16);
    write(REG_LVT_TIMER, LVT_MASKED);
    write(REG_TIMER_INIT, u32::MAX);
    let t0 = rdtsc();
    if !wait_10ms() {
        write(REG_TIMER_INIT, 0);
        return None;
    }
    let elapsed = u32::MAX - read(REG_TIMER_CUR);
    let t1 = rdtsc();
    write(REG_TIMER_INIT, 0);
    let apic_hz = elapsed as u64 * 16 * 100;
    let tsc_hz = (t1 - t0) * 100;
    Some((apic_hz, tsc_hz))
}

fn wait_pm_10ms(pm: acpi::PmTimer) -> bool {
    let target = (PM_TIMER_HZ / 100) as u32;
    let start = pm.read();
    let mut last = start;
    let mut stuck = 0u32;
    loop {
        let now = pm.read();
        if now.wrapping_sub(start) & pm.mask >= target {
            return true;
        }
        if now == last {
            stuck += 1;
            if stuck > 10_000_000 {
                return false; // counter not running
            }
        } else {
            stuck = 0;
            last = now;
        }
    }
}

fn wait_pit_10ms() -> bool {
    use crate::serial::{port_in, port_out};
    // turn on channel 2 gate, speaker off, mode 0 one shot of 10ms
    port_out(0x61, (port_in(0x61) & !0x02) | 0x01);
    port_out(0x43, 0xB0);
    let count: u16 = 11_932;
    port_out(0x42, count as u8);
    port_out(0x42, (count >> 8) as u8);
    let mut spins = 0u64;
    while port_in(0x61) & 0x20 == 0 {
        spins += 1;
        if spins > 200_000_000 {
            return false; // PIT gated off
        }
    }
    true
}

fn plausible(apic_hz: u64, tsc_hz: u64) -> bool {
    (1_000_000..=10_000_000_000).contains(&apic_hz)
        && (100_000_000..=20_000_000_000).contains(&tsc_hz)
}

fn calibrate(rsdp: Option<u64>) -> Option<(u64, u64, &'static str)> {
    if let Some(pm) = acpi::pm_timer(rsdp) {
        if let Some((a, t)) = measure(|| wait_pm_10ms(pm)) {
            if plausible(a, t) {
                return Some((a, t, "acpi pm timer"));
            }
        }
    }
    let vendor = cpuid(0, 0);
    let intel = (vendor.ebx, vendor.edx, vendor.ecx) == (0x756e_6547, 0x4965_6e69, 0x6c65_746e);
    if intel && vendor.eax >= 0x15 {
        let l = cpuid(0x15, 0);
        if l.ecx != 0 && l.eax != 0 && l.ebx != 0 {
            let crystal = l.ecx as u64;
            let tsc = crystal * l.ebx as u64 / l.eax as u64;
            if plausible(crystal, tsc) {
                return Some((crystal, tsc, "cpuid crystal clock"));
            }
        }
    }
    if let Some((a, t)) = measure(wait_pit_10ms) {
        if plausible(a, t) {
            return Some((a, t, "pit channel 2"));
        }
    }
    None
}

/// turn on the local apic and start a periodic timer at `hz` on `vector`
/// returns false (and doesn't touch the apic) if there's no apic or no
/// clock to measure with. then the caller falls back to the pit.
pub fn init(rsdp: Option<u64>, vector: u8, hz: u32) -> bool {
    let l1 = cpuid(1, 0);
    if l1.edx & (1 << 9) == 0 {
        return false;
    }
    let base = unsafe { crate::rdmsr(IA32_APIC_BASE) };
    if base & X2APIC_ENABLE != 0 {
        // firmware left it in x2apic mode, the xapic mmio is off then
        MODE.store(MODE_X2APIC, Ordering::Relaxed);
    } else if l1.ecx & (1 << 21) != 0 {
        unsafe { crate::wrmsr(IA32_APIC_BASE, base | APIC_ENABLE | X2APIC_ENABLE) };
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

    let Some((apic_hz, tsc_hz, source)) = calibrate(rsdp) else {
        write(REG_SVR, SPURIOUS_VECTOR as u32); // turn it back off
        MODE.store(MODE_NONE, Ordering::Relaxed);
        return false;
    };
    TSC_HZ.store(tsc_hz, Ordering::Relaxed);
    kprintln!(
        "[redoubt] lapic: {} mode, timer {} kHz, tsc {} MHz (via {source})",
        if MODE.load(Ordering::Relaxed) == MODE_X2APIC {
            "x2apic"
        } else {
            "xapic"
        },
        apic_hz / 1000,
        tsc_hz / 1_000_000
    );

    let initial = (apic_hz / 16 / hz as u64).clamp(1, u32::MAX as u64) as u32;
    write(REG_TIMER_DIV, DIV_16);
    write(REG_LVT_TIMER, vector as u32 | LVT_PERIODIC);
    write(REG_TIMER_INIT, initial);
    true
}
