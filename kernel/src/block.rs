//! disk numbers used by `Cap::Block` and the block syscalls.
//!
//! disk 1 is the volume. it can come from two places. on old ide (qemu's
//! default pc machine) it's the whole secondary master disk (`ata.rs`), and
//! disk 0 is the ide boot disk like before. on nvme (real laptops) it's
//! exactly one gpt partition with the redoubt type guid below. only that
//! partition's lba range is ever reachable: every request gets checked
//! against it before it goes to the controller. if there's no such
//! partition (or more than one), there is no disk 1 and it runs without
//! storage.

use spin::Mutex;

use crate::kprintln;

/// gpt partition type for a redoubt volume:
/// 716A6070-5B34-4F11-AD6C-F8A6082BEED0, in the byte order gpt uses on disk
/// (`sgdisk --typecode=N:716A6070-5B34-4F11-AD6C-F8A6082BEED0`)
pub const REDOUBT_VOLUME_TYPE: [u8; 16] = [
    0x70, 0x60, 0x6a, 0x71, 0x34, 0x5b, 0x11, 0x4f, 0xad, 0x6c, 0xf8, 0xa6, 0x08, 0x2b, 0xee, 0xd0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockError {
    NoDrive,
    Io,
    BadArgs,
}

/// lba range of the volume partition on the nvme namespace
#[derive(Clone, Copy)]
struct Window {
    first: u64,
    sectors: u64,
}

static NVME_VOLUME: Mutex<Option<Window>> = Mutex::new(None);

/// check every backend. returns how many disks caps can use
pub fn init() -> usize {
    let ata = crate::ata::init();
    if crate::ata::drive_present(1) {
        return ata;
    }
    if !crate::nvme::init() {
        return ata;
    }
    match find_volume_partition() {
        Ok(w) => {
            kprintln!(
                "[redoubt] nvme: redoubt volume partition at lba {} ({} MiB)",
                w.first,
                w.sectors / 2048
            );
            *NVME_VOLUME.lock() = Some(w);
            ata + 1
        }
        Err(why) => {
            kprintln!("[redoubt] nvme: no redoubt volume partition ({why}); storage disabled");
            ata
        }
    }
}

fn nvme_read(lba: u64, count: u16, buf: &mut [u8]) -> Result<(), BlockError> {
    let mut guard = crate::nvme::CONTROLLER.lock();
    let c = guard.as_mut().ok_or(BlockError::NoDrive)?;
    c.read(lba, count, buf).map_err(|_| BlockError::Io)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn le32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn le64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// find the one redoubt partition in the gpt, and check the
/// header and entry crcs first.
fn find_volume_partition() -> Result<Window, &'static str> {
    let disk_sectors = crate::nvme::CONTROLLER
        .lock()
        .as_ref()
        .map(|c| c.sectors)
        .ok_or("no controller")?;

    let mut hdr = [0u8; 512];
    nvme_read(1, 1, &mut hdr).map_err(|_| "cannot read gpt header")?;
    if &hdr[0..8] != b"EFI PART" {
        return Err("disk is not gpt");
    }
    let hdr_size = le32(&hdr, 12) as usize;
    if !(92..=512).contains(&hdr_size) {
        return Err("bad gpt header size");
    }
    let stored_crc = le32(&hdr, 16);
    let mut copy = hdr;
    copy[16..20].fill(0);
    if crc32(&copy[..hdr_size]) != stored_crc {
        return Err("gpt header crc mismatch");
    }
    let entries_lba = le64(&hdr, 72);
    let n_entries = le32(&hdr, 80) as usize;
    let entry_size = le32(&hdr, 84) as usize;
    let entries_crc = le32(&hdr, 88);
    if entry_size < 128 || entry_size % 8 != 0 || n_entries == 0 || n_entries > 1024 {
        return Err("bad gpt entry geometry");
    }
    let total = n_entries * entry_size;
    if total > 256 * 1024 {
        return Err("gpt entry array too large");
    }
    let mut entries = alloc::vec![0u8; total.div_ceil(512) * 512];
    let mut done = 0usize;
    while done < entries.len() {
        let n = ((entries.len() - done) / 512).min(8);
        nvme_read(
            entries_lba + (done / 512) as u64,
            n as u16,
            &mut entries[done..done + n * 512],
        )
        .map_err(|_| "cannot read gpt entries")?;
        done += n * 512;
    }
    if crc32(&entries[..total]) != entries_crc {
        return Err("gpt entries crc mismatch");
    }

    let mut found: Option<Window> = None;
    for i in 0..n_entries {
        let e = &entries[i * entry_size..(i + 1) * entry_size];
        if e[0..16] != REDOUBT_VOLUME_TYPE {
            continue;
        }
        let first = le64(e, 32);
        let last = le64(e, 40);
        if first < 34 || last < first || last >= disk_sectors {
            return Err("redoubt partition has invalid bounds");
        }
        if found.is_some() {
            return Err("more than one redoubt partition");
        }
        found = Some(Window {
            first,
            sectors: last - first + 1,
        });
    }
    found.ok_or("none with the redoubt type guid")
}

pub fn drive_present(idx: u64) -> bool {
    drive_sectors(idx) != 0
}

pub fn drive_sectors(idx: u64) -> u64 {
    if crate::ata::drive_present(idx) {
        return crate::ata::drive_sectors(idx);
    }
    match (idx, *NVME_VOLUME.lock()) {
        (1, Some(w)) => w.sectors,
        _ => 0,
    }
}

/// turn a request relative to the volume into the partition's real lbas,
/// and refuse anything that goes outside the partition
fn nvme_window(idx: u64, lba: u64, count: u16) -> Result<u64, BlockError> {
    let w = match (idx, *NVME_VOLUME.lock()) {
        (1, Some(w)) => w,
        _ => return Err(BlockError::NoDrive),
    };
    let end = lba.checked_add(count as u64).ok_or(BlockError::BadArgs)?;
    if count == 0 || end > w.sectors {
        return Err(BlockError::BadArgs);
    }
    Ok(w.first + lba)
}

pub fn read_sectors(idx: u64, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), BlockError> {
    if crate::ata::drive_present(idx) {
        return crate::ata::read_sectors(idx, lba, count, buf).map_err(|_| BlockError::Io);
    }
    let abs = nvme_window(idx, lba, count)?;
    nvme_read(abs, count, buf)
}

pub fn write_sectors(idx: u64, lba: u64, count: u16, buf: &[u8]) -> Result<(), BlockError> {
    if crate::ata::drive_present(idx) {
        return crate::ata::write_sectors(idx, lba, count, buf).map_err(|_| BlockError::Io);
    }
    let abs = nvme_window(idx, lba, count)?;
    let mut guard = crate::nvme::CONTROLLER.lock();
    let c = guard.as_mut().ok_or(BlockError::NoDrive)?;
    c.write(abs, count, buf).map_err(|_| BlockError::Io)
}
