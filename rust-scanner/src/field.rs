// field.rs — secp256k1 field mod p, field element = 4 limb u64 little-endian
// (n[0] thấp nhất). KHÔNG cấp phát heap trong vòng nóng. p = 2^256 - 2^32 - 977.
// Validate bằng `--selftest` (so toạ độ X của k*G với test vector).

pub const P: [u64; 4] = [
    0xFFFFFFFEFFFFFC2F,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
];
// p-2 (số mũ cho nghịch đảo Fermat)
pub const PM2: [u64; 4] = [
    0xFFFFFFFEFFFFFC2D,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
    0xFFFFFFFFFFFFFFFF,
];
pub const GX: [u64; 4] = [
    0x59F2815B16F81798,
    0x029BFCDB2DCE28D9,
    0x55A06295CE870B07,
    0x79BE667EF9DCBBAC,
];
pub const GY: [u64; 4] = [
    0x9C47D08FFB10D4B8,
    0xFD17B448A6855419,
    0x5DA4FBFC0E1108A8,
    0x483ADA7726A3C465,
];
// β (beta): căn bậc ba không tầm thường của 1 mod p — dùng cho endomorphism GLV
// (λ·P = (β·x, y)). Giá trị chuẩn của secp256k1.
pub const BETA: [u64; 4] = [
    0xC1396C28719501EE,
    0x9CF0497512F58995,
    0x6E64479EAC3434E9,
    0x7AE96A2B657C0710,
];
const C: u128 = 0x1000003D1; // 2^256 ≡ C (mod p)

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Fe {
    pub n: [u64; 4],
}

impl Fe {
    #[inline]
    pub fn zero() -> Fe {
        Fe { n: [0; 4] }
    }
    #[inline]
    pub fn one() -> Fe {
        Fe { n: [1, 0, 0, 0] }
    }
    #[inline]
    pub fn is_zero(&self) -> bool {
        self.n[0] | self.n[1] | self.n[2] | self.n[3] == 0
    }

    pub fn from_bytes_be(b: &[u8; 32]) -> Fe {
        let mut n = [0u64; 4];
        for i in 0..4 {
            let off = 24 - i * 8;
            n[i] = u64::from_be_bytes(b[off..off + 8].try_into().unwrap());
        }
        Fe { n }
    }
    pub fn to_bytes_be(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for i in 0..4 {
            let off = 24 - i * 8;
            out[off..off + 8].copy_from_slice(&self.n[i].to_be_bytes());
        }
        out
    }

    #[inline]
    fn ge_p(&self) -> bool {
        for i in (0..4).rev() {
            if self.n[i] < P[i] {
                return false;
            }
            if self.n[i] > P[i] {
                return true;
            }
        }
        true
    }
    #[inline]
    fn reduce_once(&mut self) {
        if self.ge_p() {
            let mut borrow = 0i128;
            for i in 0..4 {
                let cur = self.n[i] as i128 - P[i] as i128 - borrow;
                if cur < 0 {
                    self.n[i] = (cur + (1i128 << 64)) as u64;
                    borrow = 1;
                } else {
                    self.n[i] = cur as u64;
                    borrow = 0;
                }
            }
        }
    }

    pub fn add(&self, o: &Fe) -> Fe {
        let mut r = [0u64; 4];
        let mut c: u128 = 0;
        for i in 0..4 {
            let cur = self.n[i] as u128 + o.n[i] as u128 + c;
            r[i] = cur as u64;
            c = cur >> 64;
        }
        if c > 0 {
            // tràn 2^256 -> fold +C
            let mut cc = c * C;
            let mut i = 0;
            while cc > 0 && i < 4 {
                let cur = r[i] as u128 + (cc as u64) as u128;
                r[i] = cur as u64;
                cc = (cur >> 64) + (cc >> 64);
                i += 1;
            }
        }
        let mut f = Fe { n: r };
        f.reduce_once();
        f.reduce_once();
        f
    }

    pub fn sub(&self, o: &Fe) -> Fe {
        let mut r = [0u64; 4];
        let mut borrow = 0i128;
        for i in 0..4 {
            let cur = self.n[i] as i128 - o.n[i] as i128 - borrow;
            if cur < 0 {
                r[i] = (cur + (1i128 << 64)) as u64;
                borrow = 1;
            } else {
                r[i] = cur as u64;
                borrow = 0;
            }
        }
        if borrow != 0 {
            // + p
            let mut c: u128 = 0;
            for i in 0..4 {
                let cur = r[i] as u128 + P[i] as u128 + c;
                r[i] = cur as u64;
                c = cur >> 64;
            }
        }
        Fe { n: r }
    }

    pub fn mul(&self, o: &Fe) -> Fe {
        let mut t = [0u64; 8];
        for i in 0..4 {
            let mut carry: u128 = 0;
            for j in 0..4 {
                let cur = self.n[i] as u128 * o.n[j] as u128 + t[i + j] as u128 + carry;
                t[i + j] = cur as u64;
                carry = cur >> 64;
            }
            t[i + 4] = carry as u64;
        }
        reduce512(&mut t)
    }

    #[inline]
    pub fn sqr(&self) -> Fe {
        self.mul(self)
    }

    // nghịch đảo Fermat: self^(p-2)
    pub fn inv(&self) -> Fe {
        let mut res = Fe::one();
        for i in (0..256).rev() {
            res = res.sqr();
            if (PM2[i >> 6] >> (i & 63)) & 1 == 1 {
                res = res.mul(self);
            }
        }
        res
    }
}

fn reduce512(t: &mut [u64; 8]) -> Fe {
    loop {
        if t[4] | t[5] | t[6] | t[7] == 0 {
            break;
        }
        let hi = [t[4], t[5], t[6], t[7]];
        t[4] = 0;
        t[5] = 0;
        t[6] = 0;
        t[7] = 0;
        let mut carry: u128 = 0;
        for i in 0..4 {
            let cur = hi[i] as u128 * C + t[i] as u128 + carry;
            t[i] = cur as u64;
            carry = cur >> 64;
        }
        let mut idx = 4;
        let mut cc = carry;
        while cc > 0 && idx < 8 {
            let cur = t[idx] as u128 + cc;
            t[idx] = cur as u64;
            cc = cur >> 64;
            idx += 1;
        }
    }
    let mut r = Fe {
        n: [t[0], t[1], t[2], t[3]],
    };
    r.reduce_once();
    r.reduce_once();
    r
}
