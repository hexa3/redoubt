//! where everything lives on the redoubt volume. the host
//! tools (`redoubt-tools`) and storaged both use this file.
//!
//! layout (512 byte sectors, 16 MiB volume by default):
//!
//!   LBA 0            superblock (magic, active slot, generations,
//!                    dev volume key, hmac tag)
//!   LBA 1            runtime config (key value overrides, mac'd,
//!                    has a generation counter, not part of the signed image)
//!   LBA 2            slot A header
//!   LBA 4..1027      slot A payload (signed system stuff, encrypted)
//!   LBA 1034         slot B header
//!   LBA 1036..2059   slot B payload
//!   LBA 3072..16383  audit log, append only, hash chained
//!   LBA 16384..20479 app slots (8 x 256 KiB, in pairs)
//!   LBA 20480..20735 where update packages get staged
//!
//! security stuff (dev setup only):
//! - the system definition (service list, identity) is signed
//!   with ed25519, the public key is baked into the programs that check it.
//! - payloads on disk are chacha20 encrypted and hmac tagged with the
//!   volume key. on the dev setup the volume key just sits in the
//!   superblock (in plaintext lol). a real version would put it in a TPM.
//! - the audit log is hash chained, edit one record and the chain breaks.
//! - runtime key value overrides are mac'd but not signed on purpose:
//!   its state that changes, not code or rules.

pub const SECTOR: usize = 512;

pub const SUPERBLOCK_LBA: u64 = 0;
pub const CONFIG_LBA: u64 = 1;
pub const SLOT_A_HDR_LBA: u64 = 2;
pub const SLOT_A_PAYLOAD_LBA: u64 = 4;
pub const SLOT_B_HDR_LBA: u64 = 1034;
pub const SLOT_B_PAYLOAD_LBA: u64 = 1036;
pub const AUDIT_START_LBA: u64 = 3072;
pub const AUDIT_END_LBA: u64 = 16383;
/// eight 256 KiB app slots. they come in pairs (0/1, 2/3, ...).
pub const APP_START_LBA: u64 = 16384;
pub const APP_SLOT_SECTORS: u64 = 512;
pub const APP_SLOTS: usize = 8;
pub const STAGING_LBA: u64 = 20480;
pub const STAGING_SECTORS: u64 = 256;

/// how many payload bytes fit in a slot
pub const PAYLOAD_CAP: usize = 1000 * SECTOR;
/// the first sector of an app slot is for its (mac'd) info
pub const APP_PAYLOAD_CAP: usize = (APP_SLOT_SECTORS as usize - 1) * SECTOR;
/// how many audit records
pub const AUDIT_RECORDS: usize = (AUDIT_END_LBA - AUDIT_START_LBA) as usize;

pub const SB_MAGIC: &[u8; 8] = b"RDBTVOL\x00";
pub const CFG_MAGIC: &[u8; 8] = b"RDBTCFG\x00";
pub const SLOT_MAGIC: &[u8; 8] = b"RDBTSLT\x00";
pub const PKG_MAGIC: &[u8; 7] = b"RDBUPKG";
pub const APP_MAGIC: &[u8; 8] = b"RDBTAPP\x00";
pub const APP_PKG_MAGIC: &[u8; 8] = b"RDBAPKG\x00";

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

// ------------------------------------------------------------ superblock

pub const SB_KEY_OFF: usize = 0x28;
pub const SB_MAC_OFF: usize = 0x48;
pub const SB_TAG_LEN: usize = 32;

/// read the fixed fields of a superblock sector. returns
/// (active_slot, gen_a, gen_b). you still have to check it separately with
/// `superblock_mac`.
pub fn parse_superblock(sb: &[u8]) -> Option<(Option<SlotId>, u64, u64)> {
    if sb.len() < SECTOR || &sb[0..8] != SB_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(sb[8..12].try_into().ok()?);
    if version != VOL_FORMAT_VERSION {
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
    if a.len() != b.len() {
        return false;
    }
    let mut acc = 0u8;
    for i in 0..a.len() {
        acc |= a[i] ^ b[i];
    }
    acc == 0
}

// --------------------------------------------------------- runtime config

pub const CFG_TEXT_MAX: usize = 400;

/// read a runtime config sector into text (empty if it's not formatted)
/// caller checks it with `config_mac`
pub fn parse_config(sec: &[u8]) -> Option<([u8; 32], u64, &[u8])> {
    if sec.len() < SECTOR || &sec[0..8] != CFG_MAGIC {
        return None;
    }
    let gen = u64::from_le_bytes(sec[8..16].try_into().ok()?);
    let len = u16::from_le_bytes(sec[16..18].try_into().ok()?) as usize;
    if len > CFG_TEXT_MAX {
        return None;
    }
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

// ------------------------------------------------------------------ slots

pub const SLOT_STATE_EMPTY: u8 = 0;
pub const SLOT_STATE_VALID: u8 = 1;
pub const SLOT_STATE_BAD: u8 = 2;

pub const HDR_SIG_OFF: usize = 0x40;
pub const HDR_MAC_OFF: usize = 0x80;
pub const HDR_MAC_END: usize = 0xA0;

/// slot header fields
pub struct SlotHeader {
    pub slot: SlotId,
    pub state: u8,
    pub generation: u64,
    pub payload_len: u32,
    pub payload_sha: [u8; 32],
    pub signature: [u8; 64],
}

pub fn parse_slot_header(hdr: &[u8]) -> Option<SlotHeader> {
    if hdr.len() < SECTOR || &hdr[0..8] != SLOT_MAGIC {
        return None;
    }
    let slot = SlotId::from_num(hdr[8] as u32)?;
    let state = hdr[9];
    if state > SLOT_STATE_BAD {
        return None;
    }
    Some(SlotHeader {
        slot,
        state,
        generation: u64::from_le_bytes(hdr[16..24].try_into().ok()?),
        payload_len: u32::from_le_bytes(hdr[24..28].try_into().ok()?),
        payload_sha: hdr[32..64].try_into().ok()?,
        signature: hdr[HDR_SIG_OFF..HDR_SIG_OFF + 64].try_into().ok()?,
    })
}

/// write the header fields into `hdr`, the mac area at the end stays zero
/// (caller computes it over the ciphertext and puts it at HDR_MAC_OFF)
pub fn write_slot_header(
    hdr: &mut [u8],
    slot: SlotId,
    state: u8,
    generation: u64,
    payload: &[u8],
    signature: &[u8; 64],
) {
    assert!(payload.len() <= PAYLOAD_CAP);
    for b in hdr.iter_mut() {
        *b = 0;
    }
    hdr[0..8].copy_from_slice(SLOT_MAGIC);
    hdr[8] = match slot {
        SlotId::A => 1,
        SlotId::B => 2,
    };
    hdr[9] = state;
    hdr[16..24].copy_from_slice(&generation.to_le_bytes());
    hdr[24..28].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    hdr[32..64].copy_from_slice(&super::sha256::sha256(payload));
    hdr[HDR_SIG_OFF..HDR_SIG_OFF + 64].copy_from_slice(signature);
}

/// mac that ties the header fields to this slot's ciphertext
pub fn slot_mac(key: &[u8; 32], hdr: &[u8], ciphertext: &[u8]) -> [u8; 32] {
    let mut h = super::hmac::HmacSha256::new(key);
    h.update(&hdr[..HDR_MAC_OFF]);
    h.update(ciphertext);
    h.finalize()
}

pub fn slot_mac_ok(key: &[u8; 32], hdr: &[u8], ciphertext: &[u8]) -> bool {
    let expect = slot_mac(key, hdr, ciphertext);
    let got = &hdr[HDR_MAC_OFF..HDR_MAC_OFF + 32];
    constant_time_eq(&expect, got)
}

// ------------------------------------------------------- update packages
// a staged package is a sealed slot image: the exact sectors (header, gap,
// payload) that will go into the inactive slot, already encrypted and
// mac'd with the volume key by the host tools. the outer staging header
// has an ed25519 signature over that image. decrypting + digest + payload
// signature check happens when storaged mounts/commits.

pub const PKG_IMAGE_OFF: usize = 0x80;
pub const PKG_LEN_OFF: usize = 0x10;
pub const PKG_SHA_OFF: usize = 0x18;
pub const PKG_SIG_OFF: usize = 0x38; // ed25519 over the image bytes

/// full slot image size in bytes (header + gap sector + payload)
pub const SLOT_IMAGE_MAX: usize = SECTOR * (2 + (PAYLOAD_CAP / SECTOR));

/// build a whole sealed slot image: header sector, gap sector, and the
/// encrypted payload. returns the image length
pub fn build_slot_image(
    img: &mut [u8],
    generation: u64,
    payload: &[u8],
    payload_signature: &[u8; 64],
    key: &[u8; 32],
) -> usize {
    assert!(img.len() >= SLOT_IMAGE_MAX);
    for b in img.iter_mut() {
        *b = 0;
    }
    write_slot_header(
        &mut img[..SECTOR],
        SlotId::A, // slot byte doesn't matter for security here
        SLOT_STATE_VALID,
        generation,
        payload,
        payload_signature,
    );
    let nonce = seal_nonce(generation);
    let mut ct = Vec::from(payload);
    xor_in_place(key, &nonce, &mut ct);
    let mac = slot_mac(key, &img[..SECTOR], &ct);
    img[SECTOR..] // gap stays zero
        .iter_mut()
        .for_each(|b| *b = 0);
    img[HDR_MAC_OFF..HDR_MAC_OFF + 32].copy_from_slice(&mac);
    let payload_start = 2 * SECTOR;
    img[payload_start..payload_start + ct.len()].copy_from_slice(&ct);
    payload_start + ct.len()
}

use alloc::vec::Vec;
extern crate alloc;

fn xor_in_place(key: &[u8; 32], nonce: &[u8; 12], data: &mut [u8]) {
    super::chacha20::xor_stream(key, 0, nonce, data);
}

/// write a staging package around a slot image. `image_sig` is the
/// ed25519 signature over the `img` bytes, made by the host tools
pub fn write_stage_package(out: &mut [u8], img: &[u8], image_sig: &[u8; 64]) -> usize {
    assert!(out.len() >= PKG_IMAGE_OFF + img.len());
    for b in out.iter_mut() {
        *b = 0;
    }
    out[0..7].copy_from_slice(PKG_MAGIC);
    out[7] = 2; // version
    out[PKG_LEN_OFF..PKG_LEN_OFF + 8].copy_from_slice(&(img.len() as u64).to_le_bytes());
    out[PKG_SHA_OFF..PKG_SHA_OFF + 32].copy_from_slice(&super::sha256::sha256(img));
    out[PKG_SIG_OFF..PKG_SIG_OFF + 64].copy_from_slice(image_sig);
    out[PKG_IMAGE_OFF..PKG_IMAGE_OFF + img.len()].copy_from_slice(img);
    PKG_IMAGE_OFF + img.len()
}

/// read the staging header, no keys needed: gives back the image
/// bytes and its signature. you still have to verify the signature after.
pub fn parse_stage_package(buf: &[u8]) -> Option<(&[u8], [u8; 64])> {
    if buf.len() < PKG_IMAGE_OFF || &buf[0..7] != PKG_MAGIC || buf[7] != 2 {
        return None;
    }
    let len = u64::from_le_bytes(buf[PKG_LEN_OFF..PKG_LEN_OFF + 8].try_into().ok()?) as usize;
    if len == 0 || len > SLOT_IMAGE_MAX || buf.len() < PKG_IMAGE_OFF + len {
        return None;
    }
    let mut sig = [0u8; 64];
    sig.copy_from_slice(&buf[PKG_SIG_OFF..PKG_SIG_OFF + 64]);
    Some((&buf[PKG_IMAGE_OFF..PKG_IMAGE_OFF + len], sig))
}

// ------------------------------------------------------- apps / app store
//
// apps are kept separate from system updates and have their own signed
// packages. a package signs its name, version, length and payload digest,
// storaged checks it, encrypts it into the free slot of the app's pair, and
// writes its header last. the old version still works if the power dies in
// the middle of installing.

pub const APP_FORMAT_VERSION: u8 = 1;
pub const APP_STATE_EMPTY: u8 = 0;
pub const APP_STATE_VALID: u8 = 1;
pub const APP_NAME_MAX: usize = 24;
pub const APP_HDR_NAME_OFF: usize = 32;
pub const APP_HDR_SHA_OFF: usize = 64;
pub const APP_HDR_SIG_OFF: usize = 96;
pub const APP_HDR_MAC_OFF: usize = 160;
pub const APP_HDR_MAC_END: usize = 192;

/// app package info sits at the start of the existing staging
/// area. the payload comes right after and has to fit in that area.
pub const APP_PKG_HEADER: usize = 192;
pub const APP_STAGE_CAP: usize = STAGING_SECTORS as usize * SECTOR - APP_PKG_HEADER;

/// the exact bytes that get signed for every app package
/// names are zero padded.
pub const APP_SIGN_BYTES: usize = 80;

#[derive(Clone, Copy)]
pub struct AppHeader {
    pub slot: u8,
    pub name: [u8; APP_NAME_MAX],
    pub name_len: usize,
    pub payload_len: usize,
    pub version: u64,
    pub payload_sha: [u8; 32],
    pub signature: [u8; 64],
}

pub struct AppPackage<'a> {
    pub name: [u8; APP_NAME_MAX],
    pub name_len: usize,
    pub payload: &'a [u8],
    pub version: u64,
    pub payload_sha: [u8; 32],
    pub signature: [u8; 64],
}

pub fn app_slot_lba(slot: u8) -> Option<u64> {
    if (slot as usize) < APP_SLOTS {
        Some(APP_START_LBA + slot as u64 * APP_SLOT_SECTORS)
    } else {
        None
    }
}

/// which pair `slot` is in. each pair holds the current and the next version
/// of one app.
pub fn app_peer_slot(slot: u8) -> Option<u8> {
    if (slot as usize) < APP_SLOTS {
        Some(slot ^ 1)
    } else {
        None
    }
}

pub fn app_nonce(slot: u8, version: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0] = b'A';
    n[1] = slot;
    n[2..10].copy_from_slice(&version.to_le_bytes());
    n
}

pub fn app_signing_message(
    name: &[u8],
    version: u64,
    payload_len: usize,
    payload_sha: &[u8; 32],
) -> [u8; APP_SIGN_BYTES] {
    let mut out = [0u8; APP_SIGN_BYTES];
    out[0..8].copy_from_slice(b"RDBAPPV1");
    let n = name.len().min(APP_NAME_MAX);
    out[8] = n as u8;
    out[9..9 + n].copy_from_slice(&name[..n]);
    out[33..41].copy_from_slice(&version.to_le_bytes());
    out[41..45].copy_from_slice(&(payload_len as u32).to_le_bytes());
    out[45..77].copy_from_slice(payload_sha);
    out
}

pub fn app_header_mac(key: &[u8; 32], hdr: &[u8], ciphertext: &[u8]) -> [u8; 32] {
    let mut h = super::hmac::HmacSha256::new(key);
    h.update(&hdr[..APP_HDR_MAC_OFF]);
    h.update(ciphertext);
    h.finalize()
}

pub fn app_header_mac_ok(key: &[u8; 32], hdr: &[u8], ciphertext: &[u8]) -> bool {
    let expect = app_header_mac(key, hdr, ciphertext);
    constant_time_eq(&expect, &hdr[APP_HDR_MAC_OFF..APP_HDR_MAC_END])
}

pub fn write_app_header(
    hdr: &mut [u8],
    slot: u8,
    name: &[u8],
    version: u64,
    payload: &[u8],
    signature: &[u8; 64],
) -> bool {
    if hdr.len() < SECTOR
        || (slot as usize) >= APP_SLOTS
        || name.is_empty()
        || name.len() > APP_NAME_MAX
        || payload.len() > APP_PAYLOAD_CAP
    {
        return false;
    }
    for b in hdr.iter_mut() {
        *b = 0;
    }
    hdr[0..8].copy_from_slice(APP_MAGIC);
    hdr[8] = APP_FORMAT_VERSION;
    hdr[9] = APP_STATE_VALID;
    hdr[10] = slot;
    hdr[11] = name.len() as u8;
    hdr[12..16].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    hdr[16..24].copy_from_slice(&version.to_le_bytes());
    hdr[APP_HDR_NAME_OFF..APP_HDR_NAME_OFF + name.len()].copy_from_slice(name);
    hdr[APP_HDR_SHA_OFF..APP_HDR_SHA_OFF + 32].copy_from_slice(&super::sha256::sha256(payload));
    hdr[APP_HDR_SIG_OFF..APP_HDR_SIG_OFF + 64].copy_from_slice(signature);
    true
}

pub fn parse_app_header(hdr: &[u8]) -> Option<AppHeader> {
    if hdr.len() < SECTOR || &hdr[0..8] != APP_MAGIC || hdr[8] != APP_FORMAT_VERSION {
        return None;
    }
    if hdr[9] != APP_STATE_VALID || (hdr[10] as usize) >= APP_SLOTS {
        return None;
    }
    let name_len = hdr[11] as usize;
    let payload_len = u32::from_le_bytes(hdr[12..16].try_into().ok()?) as usize;
    if name_len == 0 || name_len > APP_NAME_MAX || payload_len == 0 || payload_len > APP_PAYLOAD_CAP
    {
        return None;
    }
    let mut name = [0u8; APP_NAME_MAX];
    name.copy_from_slice(&hdr[APP_HDR_NAME_OFF..APP_HDR_NAME_OFF + APP_NAME_MAX]);
    let mut payload_sha = [0u8; 32];
    payload_sha.copy_from_slice(&hdr[APP_HDR_SHA_OFF..APP_HDR_SHA_OFF + 32]);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&hdr[APP_HDR_SIG_OFF..APP_HDR_SIG_OFF + 64]);
    Some(AppHeader {
        slot: hdr[10],
        name,
        name_len,
        payload_len,
        version: u64::from_le_bytes(hdr[16..24].try_into().ok()?),
        payload_sha,
        signature,
    })
}

pub fn write_app_stage_package(
    out: &mut [u8],
    name: &[u8],
    version: u64,
    payload: &[u8],
    signature: &[u8; 64],
) -> Option<usize> {
    if out.len() < APP_PKG_HEADER + payload.len()
        || name.is_empty()
        || name.len() > APP_NAME_MAX
        || payload.is_empty()
        || payload.len() > APP_STAGE_CAP
    {
        return None;
    }
    for b in out.iter_mut() {
        *b = 0;
    }
    out[0..8].copy_from_slice(APP_PKG_MAGIC);
    out[8] = APP_FORMAT_VERSION;
    out[9] = name.len() as u8;
    out[12..16].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    out[16..24].copy_from_slice(&version.to_le_bytes());
    out[APP_HDR_NAME_OFF..APP_HDR_NAME_OFF + name.len()].copy_from_slice(name);
    out[APP_HDR_SHA_OFF..APP_HDR_SHA_OFF + 32].copy_from_slice(&super::sha256::sha256(payload));
    out[APP_HDR_SIG_OFF..APP_HDR_SIG_OFF + 64].copy_from_slice(signature);
    out[APP_PKG_HEADER..APP_PKG_HEADER + payload.len()].copy_from_slice(payload);
    Some(APP_PKG_HEADER + payload.len())
}

pub fn parse_app_stage_package(buf: &[u8]) -> Option<AppPackage<'_>> {
    if buf.len() < APP_PKG_HEADER || &buf[0..8] != APP_PKG_MAGIC || buf[8] != APP_FORMAT_VERSION {
        return None;
    }
    let name_len = buf[9] as usize;
    let payload_len = u32::from_le_bytes(buf[12..16].try_into().ok()?) as usize;
    if name_len == 0 || name_len > APP_NAME_MAX || payload_len == 0 || payload_len > APP_STAGE_CAP {
        return None;
    }
    let end = APP_PKG_HEADER.checked_add(payload_len)?;
    if end > buf.len() {
        return None;
    }
    let mut name = [0u8; APP_NAME_MAX];
    name.copy_from_slice(&buf[APP_HDR_NAME_OFF..APP_HDR_NAME_OFF + APP_NAME_MAX]);
    let mut payload_sha = [0u8; 32];
    payload_sha.copy_from_slice(&buf[APP_HDR_SHA_OFF..APP_HDR_SHA_OFF + 32]);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&buf[APP_HDR_SIG_OFF..APP_HDR_SIG_OFF + 64]);
    Some(AppPackage {
        name,
        name_len,
        payload: &buf[APP_PKG_HEADER..end],
        version: u64::from_le_bytes(buf[16..24].try_into().ok()?),
        payload_sha,
        signature,
    })
}

// ----------------------------------------------------------- audit log

pub const AUD_MAGIC: u32 = 0x31445541; // "AUD1" little endian
pub const AUD_DATA_MAX: usize = 424;
pub const AUD_DIGEST_OFF: usize = 0x1E0;

/// write one audit record. `prev` is the previous record's digest
/// (zeros for the first record). returns this record's own digest
pub fn write_audit_record(
    rec: &mut [u8],
    seq: u64,
    tick: u64,
    event: u8,
    aux: u8,
    data: &[u8],
    prev: &[u8; 32],
) -> [u8; 32] {
    assert!(data.len() <= AUD_DATA_MAX);
    for b in rec.iter_mut() {
        *b = 0;
    }
    rec[0..4].copy_from_slice(&AUD_MAGIC.to_le_bytes());
    rec[4..12].copy_from_slice(&seq.to_le_bytes());
    rec[12..20].copy_from_slice(&tick.to_le_bytes());
    rec[20] = event;
    rec[21] = aux;
    rec[22..24].copy_from_slice(&(data.len() as u16).to_le_bytes());
    rec[24..56].copy_from_slice(prev);
    rec[56..56 + data.len()].copy_from_slice(data);
    let digest = super::sha256::sha256(&rec[..AUD_DIGEST_OFF]);
    rec[AUD_DIGEST_OFF..AUD_DIGEST_OFF + 32].copy_from_slice(&digest);
    digest
}

/// what happened when checking a record while replaying the log
pub enum AuditCheck {
    Valid(u64),
    /// empty sector, end of the log
    End,
    /// broken or tampered record, chain breaks here
    Broken,
}

pub fn check_audit_record(rec: &[u8], expected_seq: u64, expected_prev: &[u8; 32]) -> AuditCheck {
    if rec.len() < SECTOR {
        return AuditCheck::Broken;
    }
    if u32::from_le_bytes(rec[0..4].try_into().unwrap()) == 0 {
        return AuditCheck::End;
    }
    if u32::from_le_bytes(rec[0..4].try_into().unwrap()) != AUD_MAGIC {
        return AuditCheck::Broken;
    }
    let seq = u64::from_le_bytes(rec[4..12].try_into().unwrap());
    if seq != expected_seq {
        return AuditCheck::Broken;
    }
    if !constant_time_eq(&rec[24..56], expected_prev) {
        return AuditCheck::Broken;
    }
    let digest = super::sha256::sha256(&rec[..AUD_DIGEST_OFF]);
    if !constant_time_eq(&digest, &rec[AUD_DIGEST_OFF..AUD_DIGEST_OFF + 32]) {
        return AuditCheck::Broken;
    }
    AuditCheck::Valid(seq)
}
