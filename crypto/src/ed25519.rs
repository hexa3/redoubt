//! ed25519 (rfc 8032), starting with the field math:
//! numbers mod p = 2^255 - 19 in five 51-bit limbs.

#[derive(Clone, Copy)]
struct Fe([u64; 5]);

const MASK51: u64 = (1u64 << 51) - 1;

/// 2p limb by limb (limbs can go past 2^51, they're just
/// coefficients). makes sure `a + 2P - b >= 0` for any loosely reduced
/// numbers.
const TWO_P_LIMBS: [u64; 5] = [
    2 * (MASK51 - 18),
    2 * MASK51,
    2 * MASK51,
    2 * MASK51,
    2 * MASK51,
];

impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    fn from_u64(v: u64) -> Fe {
        Fe([v & MASK51, v >> 51, 0, 0, 0])
    }

    fn from_bytes(b: &[u8; 32]) -> Fe {
        fn le64(s: &[u8]) -> u64 {
            let mut w = [0u8; 8];
            w.copy_from_slice(&s[..8]);
            u64::from_le_bytes(w)
        }
        Fe([
            le64(&b[0..8]) & MASK51,
            (le64(&b[6..14]) >> 3) & MASK51,
            (le64(&b[12..20]) >> 6) & MASK51,
            (le64(&b[19..27]) >> 1) & MASK51,
            (le64(&b[24..32]) >> 12) & MASK51,
        ])
    }

    /// little endian bytes, fully reduced
    fn to_bytes(self) -> [u8; 32] {
        const M: u64 = MASK51;
        let mut l = self.0;
        // carry once
        let c = l[4] >> 51;
        l[4] &= M;
        l[0] += c * 19;
        for i in 0..4 {
            let ci = l[i] >> 51;
            l[i] &= M;
            l[i + 1] += ci;
        }
        // pack into four u64s, little endian
        let s0 = l[0] | (l[1] << 51);
        let s1 = (l[1] >> 13) | (l[2] << 38);
        let s2 = (l[2] >> 26) | (l[3] << 25);
        let s3 = (l[3] >> 39) | (l[4] << 12);
        // after folding it's below 2^255, now reduce it mod
        // p = 2^255 - 19, at most one subtract needed
        let ws = [s0, s1, s2, s3];
        const PW: [u64; 4] = [
            0xffff_ffff_ffff_ffed,
            u64::MAX,
            u64::MAX,
            0x7fff_ffff_ffff_ffff,
        ];
        // ws >= PW? top lane first
        let mut geq_p = core::cmp::Ordering::Equal;
        for i in (0..4).rev() {
            match ws[i].cmp(&PW[i]) {
                core::cmp::Ordering::Equal => continue,
                other => {
                    geq_p = other;
                    break;
                }
            }
        }
        let mut rw = ws;
        if geq_p != core::cmp::Ordering::Less {
            let mut br: i128 = 0;
            for i in 0..4 {
                let cur = ws[i] as i128 - PW[i] as i128 - br;
                if cur < 0 {
                    rw[i] = (cur + (1i128 << 64)) as u64;
                    br = 1;
                } else {
                    rw[i] = cur as u64;
                    br = 0;
                }
            }
            debug_assert_eq!(br, 0);
        }

        let mut out = [0u8; 32];
        out[0..8].copy_from_slice(&rw[0].to_le_bytes());
        out[8..16].copy_from_slice(&rw[1].to_le_bytes());
        out[16..24].copy_from_slice(&rw[2].to_le_bytes());
        out[24..32].copy_from_slice(&rw[3].to_le_bytes());
        out
    }

    fn weak_reduce(mut self) -> Fe {
        for i in 0..4 {
            let c = self.0[i] >> 51;
            self.0[i] &= MASK51;
            self.0[i + 1] += c;
        }
        let c = self.0[4] >> 51;
        self.0[4] &= MASK51;
        self.0[0] += c * 19;
        self
    }

    fn add(self, rhs: Fe) -> Fe {
        let mut r = [0u64; 5];
        for ((out, lhs), rhs) in r.iter_mut().zip(self.0).zip(rhs.0) {
            *out = lhs + rhs;
        }
        Fe(r).weak_reduce()
    }

    fn sub(self, rhs: Fe) -> Fe {
        let a = self.weak_reduce();
        let b = rhs.weak_reduce();
        let mut r = [0u64; 5];
        for i in 0..5 {
            // a_i + 2p_i >= b_i.
            r[i] = a.0[i] + TWO_P_LIMBS[i] - b.0[i];
        }
        Fe(r).weak_reduce()
    }

    fn neg(self) -> Fe {
        Fe::ZERO.sub(self)
    }

}
