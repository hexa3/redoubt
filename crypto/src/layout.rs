//! where everything lives on the redoubt volume. the plan is for the
//! host tools and storaged to both use this file.
//!
//! layout (512 byte sectors, 16 MiB volume by default):
//!
//!   LBA 0            superblock (magic, active slot, generations,
//!                    dev volume key, hmac tag)
//!   LBA 1            runtime config (key value overrides, mac'd,
//!                    has a generation counter, not part of the signed image)
//!   LBA 2            slot A header
//!   LBA 4..1027      slot A payload
//!   LBA 1034         slot B header
//!   LBA 1036..2059   slot B payload
//!
//! security stuff (dev setup only):
//! - runtime key value overrides are mac'd but not signed on purpose:
//!   its state that changes, not code or rules.

pub const SECTOR: usize = 512;

pub const SUPERBLOCK_LBA: u64 = 0;

pub const CONFIG_LBA: u64 = 1;

pub const SLOT_A_HDR_LBA: u64 = 2;

pub const SLOT_A_PAYLOAD_LBA: u64 = 4;

pub const SLOT_B_HDR_LBA: u64 = 1034;

pub const SLOT_B_PAYLOAD_LBA: u64 = 1036;

pub const SB_MAGIC: &[u8; 8] = b"RDBTVOL\x00";

pub const CFG_MAGIC: &[u8; 8] = b"RDBTCFG\x00";

pub const VOL_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotId {
    A,
    B,
}

impl SlotId {
    pub fn other(self) -> SlotId {
        match self {
            SlotId::A => SlotId::B,
            SlotId::B => SlotId::A,
        }
    }
    /// how active_slot is stored in the superblock
    pub fn num(self) -> u32 {
        match self {
            SlotId::A => 1,
            SlotId::B => 2,
        }
    }
    pub fn from_num(n: u32) -> Option<SlotId> {
        match n {
            1 => Some(SlotId::A),
            2 => Some(SlotId::B),
            _ => None,
        }
    }
    pub fn hdr_lba(self) -> u64 {
        match self {
            SlotId::A => SLOT_A_HDR_LBA,
            SlotId::B => SLOT_B_HDR_LBA,
        }
    }
    pub fn payload_lba(self) -> u64 {
        match self {
            SlotId::A => SLOT_A_PAYLOAD_LBA,
            SlotId::B => SLOT_B_PAYLOAD_LBA,
        }
    }
    /// 12 byte chacha20 nonce that ties slot payloads to a generation. the
    /// slot byte is not mixed in on purpose: update packages are a
    /// sealed slot image that has to decrypt the same no matter which slot
    /// installs it.
    pub fn data_nonce(self, purpose: u8, gen: u64) -> [u8; 12] {
        let _ = self;
        let mut n = [0u8; 12];
        n[0] = purpose;
        n[2..10].copy_from_slice(&gen.to_le_bytes());
        n
    }
}

/// the one nonce for sealed slot payloads (used by the host tools,
/// update packages, and storaged)
pub fn seal_nonce(gen: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0] = b'S';
    n[2..10].copy_from_slice(&gen.to_le_bytes());
    n
}

pub const SB_KEY_OFF: usize = 0x28;

pub const SB_MAC_OFF: usize = 0x48;

pub const SB_TAG_LEN: usize = 32;

/// read the fixed fields of a superblock sector. returns
/// (active_slot, gen_a, gen_b). you still have to check it seperately with
/// `superblock_mac`.
pub fn parse_superblock(sb: &[u8]) -> Option<(Option<SlotId>, u64, u64)> {
    if sb.len() < SECTOR || &sb[0..8] != SB_MAGIC {
        return None;
    }
    let active = SlotId::from_num(u32::from_le_bytes(sb[16..20].try_into().ok()?));
    let gen_a = u64::from_le_bytes(sb[24..32].try_into().ok()?);
    let gen_b = u64::from_le_bytes(sb[32..40].try_into().ok()?);
    Some((active, gen_a, gen_b))
}

pub fn write_superblock(
    sb: &mut [u8],
    active: Option<SlotId>,
    gen_a: u64,
    gen_b: u64,
    key: &[u8; 32],
) {
    for b in sb.iter_mut() {
        *b = 0;
    }
    sb[0..8].copy_from_slice(SB_MAGIC);
    sb[8..12].copy_from_slice(&VOL_FORMAT_VERSION.to_le_bytes());
    let act = active.map(|s| s.num()).unwrap_or(0);
    sb[16..20].copy_from_slice(&act.to_le_bytes());
    sb[24..32].copy_from_slice(&gen_a.to_le_bytes());
    sb[32..40].copy_from_slice(&gen_b.to_le_bytes());
    sb[SB_KEY_OFF..SB_KEY_OFF + 32].copy_from_slice(key);
    let mac = super::hmac::HmacSha256::oneshot(key, &sb[..SB_MAC_OFF]);
    sb[SB_MAC_OFF..SB_MAC_OFF + 32].copy_from_slice(&mac);
}

/// hmac over the start of the superblock, keyed with the volume key itself
pub fn superblock_mac(key: &[u8; 32], sb: &[u8]) -> [u8; 32] {
    super::hmac::HmacSha256::oneshot(key, &sb[..SB_MAC_OFF])
}

pub fn superblock_valid(key: &[u8; 32], sb: &[u8]) -> bool {
    let expect = superblock_mac(key, sb);
    let got = &sb[SB_MAC_OFF..SB_MAC_OFF + 32];
    constant_time_eq(&expect, got)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut acc = 0u8;
    for i in 0..a.len() {
        acc |= a[i] ^ b[i];
    }
    acc == 0
}

pub const CFG_TEXT_MAX: usize = 400;

/// read a runtime config sector into text (empty if it's not formatted)
/// caller checks it with `config_mac`
pub fn parse_config(sec: &[u8]) -> Option<([u8; 32], u64, &[u8])> {
    if sec.len() < SECTOR || &sec[0..8] != CFG_MAGIC {
        return None;
    }
    let gen = u64::from_le_bytes(sec[8..16].try_into().ok()?);
    let len = u16::from_le_bytes(sec[16..18].try_into().ok()?) as usize;
    let mut mac = [0u8; 32];
    mac.copy_from_slice(&sec[448..480]);
    Some((mac, gen, &sec[32..32 + len]))
}

pub fn write_config(sec: &mut [u8], gen: u64, text: &[u8], key: &[u8; 32]) {
    assert!(text.len() <= CFG_TEXT_MAX);
    for b in sec.iter_mut() {
        *b = 0;
    }
    sec[0..8].copy_from_slice(CFG_MAGIC);
    sec[8..16].copy_from_slice(&gen.to_le_bytes());
    sec[16..18].copy_from_slice(&(text.len() as u16).to_le_bytes());
    sec[32..32 + text.len()].copy_from_slice(text);
    let mac = super::hmac::HmacSha256::oneshot(key, &sec[..448]);
    sec[448..480].copy_from_slice(&mac);
}

pub fn config_mac(key: &[u8; 32], sec: &[u8]) -> [u8; 32] {
    super::hmac::HmacSha256::oneshot(key, &sec[..448])
}
