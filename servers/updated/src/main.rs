#![no_std]
#![no_main]

extern crate alloc;

use redoubt_crypto::ed25519;
use redoubt_crypto::layout;
use redoubt_userlib::{sys, CapSlot};

// redoubt-updated: the update agent.
//
// storaged spawns one for each update with exactly two caps: slot 0 can
// read the update package staging area, slot 1 can write the inactive
// slot (header + gap + payload).
//
// the staged package is an ed25519 signed sealed slot image (see crypto::layout).
// the agent doesn't have the volume key and never sees plaintext: it checks the
// image signature against the baked in public key and copies the checked bytes as
// is into the inactive slot. decrypting, digest, and payload signature checks
// happen later when storaged mounts / commits.
//
// exit codes: 0 applied, 16 bad signature, 17 broken or missing package,
// 18 staging io error, 19 writing the slot failed.

static PUB_KEY_BYTES: &[u8] = include_bytes!(env!("REDOUBT_STORE_PUB_FILE"));

fn pub_key() -> [u8; ed25519::PUBLIC_LEN] {
    let mut k = [0u8; 32];
    let hex = core::str::from_utf8(PUB_KEY_BYTES).unwrap_or("").trim();
    for i in 0..32 {
        k[i] = u8::from_str_radix(hex.get(i * 2..i * 2 + 2).unwrap_or("zz"), 16).unwrap_or(0);
    }
    k
}

#[no_mangle]
fn main() -> ! {
    // agents don't print anything: results go through the exit code + audit log.
    let stage_cap = CapSlot(0);
    let slot_cap = CapSlot(1);

    // ---- read the staged package ----
    let mut pkg = alloc::vec![0u8; layout::STAGING_SECTORS as usize * layout::SECTOR];
    {
        // block caps address their window relatively: our stage
        // read cap starts at the real staging area, offset 0 is its start.
        let mut done = 0usize;
        while done < pkg.len() {
            let take = (pkg.len() - done).min(8 * layout::SECTOR);
            let sectors = ((take + layout::SECTOR - 1) / layout::SECTOR) as u16;
            let rel_lba = (done / layout::SECTOR) as u64;
            if redoubt_userlib::block_read(stage_cap, rel_lba, sectors, &mut pkg[done..done + take])
                .is_err()
            {
                sys::exit(18);
            }
            done += take;
        }
    }

    // ---- parse it (no keys needed) ----
    let Some((image, sig)) = layout::parse_stage_package(&pkg) else {
        sys::exit(17);
    };

    // ---- is it real: ed25519 over the exact bytes we will install ----
    if ed25519::verify(&pub_key(), image, &sig) != Ok(()) {
        sys::exit(16);
    }

    // ---- copy into the inactive slot ----
    // our write cap covers [hdr_lba, hdr_lba + 2 + payload_sectors), the
    // image layout matches that, starting at offset 0.
    {
        let mut lba_off = 0u64;
        let mut done = 0usize;
        while done < image.len() {
            let take = (image.len() - done).min(8 * layout::SECTOR);
            let sectors = ((take + layout::SECTOR - 1) / layout::SECTOR) as u16;
            // the last chunk gets zero padded up to the sector boundary
            let mut padded = [0u8; 8 * layout::SECTOR];
            padded[..take].copy_from_slice(&image[done..done + take]);
            if redoubt_userlib::block_write(slot_cap, lba_off, sectors, &padded).is_err() {
                sys::exit(19);
            }
            lba_off += sectors as u64;
            done += take;
        }
    }

    sys::exit(0)
}
