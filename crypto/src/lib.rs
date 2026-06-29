//! redoubt's crypto
//!
//! everything here has no allocations and is `no_std`. the same code runs
//! in the host tools and inside redoubt programs: sha256/hmac-sha256 for
//! hashes and record macs, sha512 + ed25519 for signing images (rfc 8032),
//! and chacha20 for encrypting the volume (rfc 8439).

#![no_std]

pub mod chacha20;
pub mod ed25519;
pub mod hmac;
pub mod layout;
pub mod sha256;
pub mod sha512;
