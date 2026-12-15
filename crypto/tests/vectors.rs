//! known answer tests for redoubt's crypto, checked against the published
//! test vectors (FIPS 180-2, RFC 4231, RFC 8032, RFC 8439). run them with
//! `cargo test -p redoubt-crypto`.
//!
//! a few of these exist because of real bugs: the sha256 length one would
//! have caught bytes vs bits, and the chacha20 multi block ones would have
//! caught the counter that never moved.

use redoubt_crypto::{chacha20, ed25519, hmac::HmacSha256, sha256, sha512};

fn hex(s: &str) -> Vec<u8> {
    assert!(s.len() % 2 == 0, "odd hex length");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn arr<const N: usize>(s: &str) -> [u8; N] {
    hex(s).try_into().expect("wrong length")
}

// ------------------------------------------------------------------ sha256

#[test]
fn sha256_empty() {
    assert_eq!(
        sha256::sha256(b"").to_vec(),
        hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    );
}

#[test]
fn sha256_abc() {
    assert_eq!(
        sha256::sha256(b"abc").to_vec(),
        hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
}

#[test]
fn sha256_two_blocks() {
    // 56 bytes, so the length has to spill into a second block
    assert_eq!(
        sha256::sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").to_vec(),
        hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
    );
}

#[test]
fn sha256_million_a_in_odd_chunks() {
    // feeding it in uneven pieces checks the buffering in update()
    let data = vec![b'a'; 1_000_000];
    let mut h = sha256::Sha256::new();
    for chunk in data.chunks(997) {
        h.update(chunk);
    }
    assert_eq!(
        h.finalize().to_vec(),
        hex("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
    );
}

// ------------------------------------------------------------------ sha512

#[test]
fn sha512_empty() {
    assert_eq!(
        sha512::sha512(b"").to_vec(),
        hex(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        )
    );
}

#[test]
fn sha512_abc() {
    assert_eq!(
        sha512::sha512(b"abc").to_vec(),
        hex(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        )
    );
}

#[test]
fn sha512_two_blocks() {
    let msg = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmn\
hijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
    assert_eq!(
        sha512::sha512(msg).to_vec(),
        hex(
            "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018\
             501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909"
        )
    );
}

// ------------------------------------------------------------ hmac-sha256

#[test]
fn hmac_rfc4231_case1() {
    assert_eq!(
        HmacSha256::oneshot(&[0x0b; 20], b"Hi There").to_vec(),
        hex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
    );
}

#[test]
fn hmac_rfc4231_case2() {
    assert_eq!(
        HmacSha256::oneshot(b"Jefe", b"what do ya want for nothing?").to_vec(),
        hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
    );
}

#[test]
fn hmac_rfc4231_case6_long_key() {
    // a key longer than the block size has to be hashed first
    assert_eq!(
        HmacSha256::oneshot(
            &[0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First"
        )
        .to_vec(),
        hex("60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54")
    );
}

#[test]
fn hmac_streaming_matches_oneshot() {
    let mut m = HmacSha256::new(b"Jefe");
    m.update(b"what do ya ");
    m.update(b"want for nothing?");
    assert_eq!(
        m.finalize(),
        HmacSha256::oneshot(b"Jefe", b"what do ya want for nothing?")
    );
}

// ---------------------------------------------------------------- ed25519

struct EdCase {
    seed: &'static str,
    public: &'static str,
    msg: &'static str,
    sig: &'static str,
}

// RFC 8032 section 7.1, tests 1 to 3
const ED_CASES: [EdCase; 3] = [
    EdCase {
        seed: "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        public: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        msg: "",
        sig: "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
              5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    },
    EdCase {
        seed: "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
        public: "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
        msg: "72",
        sig: "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
              085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
    },
    EdCase {
        seed: "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
        public: "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
        msg: "af82",
        sig: "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
              18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
    },
];

#[test]
fn ed25519_public_keys() {
    // the "some public keys came out wrong" bug lived here
    for c in &ED_CASES {
        assert_eq!(
            ed25519::public_from_seed(&arr(c.seed)).to_vec(),
            hex(c.public),
            "seed {}",
            c.seed
        );
    }
}

#[test]
fn ed25519_signatures() {
    for c in &ED_CASES {
        assert_eq!(
            ed25519::sign(&arr(c.seed), &hex(c.msg)).to_vec(),
            hex(c.sig),
            "seed {}",
            c.seed
        );
    }
}

#[test]
fn ed25519_verify_accepts_good() {
    for c in &ED_CASES {
        assert_eq!(
            ed25519::verify(&arr(c.public), &hex(c.msg), &arr(c.sig)),
            Ok(())
        );
    }
}

#[test]
fn ed25519_verify_rejects_tampering() {
    let c = &ED_CASES[1];
    let public: [u8; 32] = arr(c.public);
    let sig: [u8; 64] = arr(c.sig);

    // one flipped bit in the message
    assert!(ed25519::verify(&public, &[0x73], &sig).is_err());

    // one flipped bit anywhere in the signature
    for byte in [0, 31, 32, 63] {
        let mut bad = sig;
        bad[byte] ^= 0x01;
        assert!(
            ed25519::verify(&public, &hex(c.msg), &bad).is_err(),
            "byte {byte}"
        );
    }

    // right signature, wrong key
    let other: [u8; 32] = arr(ED_CASES[0].public);
    assert!(ed25519::verify(&other, &hex(c.msg), &sig).is_err());
}

#[test]
fn ed25519_rejects_s_out_of_range() {
    // S = L is not reduced, strict verify has to say Malformed
    let c = &ED_CASES[0];
    let mut sig: [u8; 64] = arr(c.sig);
    sig[32..].copy_from_slice(&hex(
        "edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010",
    ));
    assert_eq!(
        ed25519::verify(&arr(c.public), &hex(c.msg), &sig),
        Err(ed25519::VerifyError::Malformed)
    );
}

// --------------------------------------------------------------- chacha20

const KEY: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

#[test]
fn chacha20_rfc8439_block() {
    // section 2.3.2
    let out = chacha20::block(&arr(KEY), 1, &arr("000000090000004a00000000"));
    assert_eq!(
        out.to_vec(),
        hex(
            "10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e\
             d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e"
        )
    );
}

#[test]
fn chacha20_rfc8439_encrypt() {
    // section 2.4.2, 114 bytes so it runs over two blocks
    let mut data = b"Ladies and Gentlemen of the class of '99: If I could offer you \
only one tip for the future, sunscreen would be it."
        .to_vec();
    chacha20::xor_stream(&arr(KEY), 1, &arr("000000000000004a00000000"), &mut data);
    assert_eq!(
        data,
        hex(
            "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b\
             f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8\
             07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736\
             5af90bbf74a35be6b40b8eedf2785e42874d"
        )
    );
}

#[test]
fn chacha20_counter_moves_every_block() {
    // regression for the counter that never moved: every 64 byte block of
    // keystream has to be different from the one before it
    let key = arr(KEY);
    let nonce = [7u8; 12];
    let mut ks = vec![0u8; 64 * 4];
    chacha20::xor_stream(&key, 0, &nonce, &mut ks);
    for i in 0..4 {
        assert_eq!(
            &ks[i * 64..(i + 1) * 64],
            &chacha20::block(&key, i as u32, &nonce)[..]
        );
    }
    assert_ne!(&ks[0..64], &ks[64..128]);
}

#[test]
fn chacha20_round_trips() {
    let key = arr(KEY);
    let nonce = [1u8; 12];
    let plain: Vec<u8> = (0..1000u32).map(|i| (i * 31) as u8).collect();
    let mut data = plain.clone();
    chacha20::xor_stream(&key, 5, &nonce, &mut data);
    assert_ne!(data, plain);
    chacha20::xor_stream(&key, 5, &nonce, &mut data);
    assert_eq!(data, plain);
}
