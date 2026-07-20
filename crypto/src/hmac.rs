//! hmac-sha256 (rfc 2104). used for the superblock/slot checks and
//! the audit record macs

use crate::sha256::{sha256, Sha256, DIGEST_LEN};

pub const TAG_LEN: usize = DIGEST_LEN;

const BLOCK: usize = 64;

pub struct HmacSha256 {
    inner: Sha256,
    outer: Sha256,
}

impl HmacSha256 {
    pub fn new(key: &[u8]) -> Self {
        let mut k = [0u8; BLOCK];
        if key.len() > BLOCK {
            let d = sha256(key);
            k[..DIGEST_LEN].copy_from_slice(&d);
        } else {
            k[..key.len()].copy_from_slice(key);
        }
        let mut ipad = [0x36u8; BLOCK];
        let mut opad = [0x5cu8; BLOCK];
        for i in 0..BLOCK {
            ipad[i] ^= k[i];
            opad[i] ^= k[i];
        }
        let mut inner = Sha256::new();
        inner.update(&ipad);
        let mut outer = Sha256::new();
        outer.update(&opad);
        HmacSha256 { inner, outer }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    pub fn finalize(mut self) -> [u8; TAG_LEN] {
        let inner_tag = self.inner.finalize();
        self.outer.update(&inner_tag);
        self.outer.finalize()
    }

    pub fn oneshot(key: &[u8], data: &[u8]) -> [u8; TAG_LEN] {
        let mut m = Self::new(key);
        m.update(data);
        m.finalize()
    }
}
