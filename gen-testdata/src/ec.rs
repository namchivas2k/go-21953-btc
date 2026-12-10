// ec.rs — điểm EC Jacobian trên secp256k1 (port công thức jdbl/jaddA từ bản browser,
// đã pass test vector). Scalar k dùng U256 (4 limb u64 little-endian, wrap 2^256).
use crate::field::{Fe, GX, GY};

#[derive(Clone, Copy)]
pub struct J {
    pub x: Fe,
    pub y: Fe,
    pub z: Fe,
}

impl J {
    #[inline]
    pub fn inf() -> J {
        J { x: Fe::one(), y: Fe::one(), z: Fe::zero() }
    }
    #[inline]
    pub fn is_inf(&self) -> bool {
        self.z.is_zero()
    }

    // nhân đôi (dbl-2009-l)
    pub fn dbl(&self) -> J {
        if self.z.is_zero() || self.y.is_zero() {
            return J::inf();
        }
        let a = self.x.sqr();
        let b = self.y.sqr();
        let c = b.sqr();
        let mut d = self.x.add(&b);
        d = d.sqr().sub(&a).sub(&c);
        d = d.add(&d);
        let e = a.add(&a).add(&a); // 3a
        let f = e.sqr();
        let x3 = f.sub(&d).sub(&d);
        let dx3 = d.sub(&x3);
        let c2 = c.add(&c);
        let c4 = c2.add(&c2);
        let c8 = c4.add(&c4);
        let y3 = e.mul(&dx3).sub(&c8);
        let z3 = self.y.mul(&self.z);
        let z3 = z3.add(&z3);
        J { x: x3, y: y3, z: z3 }
    }

    // cộng điểm Jacobian + điểm affine (x2,y2) (madd-2007-bl)
    pub fn add_affine(&self, x2: &Fe, y2: &Fe) -> J {
        if self.z.is_zero() {
            return J { x: *x2, y: *y2, z: Fe::one() };
        }
        let z1z1 = self.z.sqr();
        let u2 = x2.mul(&z1z1);
        let s2 = y2.mul(&self.z).mul(&z1z1);
        let h = u2.sub(&self.x);
        let r0 = s2.sub(&self.y);
        if h.is_zero() {
            if r0.is_zero() {
                return self.dbl();
            }
            return J::inf();
        }
        let hh = h.sqr();
        let i = {
            let t = hh.add(&hh);
            t.add(&t)
        }; // 4*hh
        let j = h.mul(&i);
        let r = r0.add(&r0); // 2*(s2-y1)
        let v = self.x.mul(&i);
        let x3 = r.sqr().sub(&j).sub(&v).sub(&v);
        let y3 = {
            let vx3 = v.sub(&x3);
            let t = r.mul(&vx3);
            let yj = self.y.mul(&j);
            let yj2 = yj.add(&yj);
            t.sub(&yj2)
        };
        let z3 = {
            let zh = self.z.add(&h);
            zh.sqr().sub(&z1z1).sub(&hh)
        };
        J { x: x3, y: y3, z: z3 }
    }

    // toạ độ affine (x,y) — một phép nghịch đảo.
    pub fn affine(&self) -> (Fe, Fe) {
        let zi = self.z.inv();
        let z2 = zi.sqr();
        (self.x.mul(&z2), self.y.mul(&z2).mul(&zi))
    }
}

// k*G bằng double-and-add (chỉ dùng add_affine với G, giống bản browser).
pub fn scalar_mul_g(k: &U256) -> J {
    let gx = Fe { n: GX };
    let gy = Fe { n: GY };
    let mut r = J::inf();
    for i in (0..256).rev() {
        r = r.dbl();
        if k.bit(i) {
            r = r.add_affine(&gx, &gy);
        }
    }
    r
}

// U256: scalar 256-bit (4 limb u64 little-endian), cộng wrap 2^256.
#[derive(Clone, Copy)]
pub struct U256(pub [u64; 4]);

impl U256 {
    pub fn from_u64(v: u64) -> U256 {
        U256([v, 0, 0, 0])
    }
    pub fn from_bytes_be(b: &[u8; 32]) -> U256 {
        let mut n = [0u64; 4];
        for i in 0..4 {
            let off = 24 - i * 8;
            n[i] = u64::from_be_bytes(b[off..off + 8].try_into().unwrap());
        }
        U256(n)
    }
    #[inline]
    pub fn bit(&self, i: usize) -> bool {
        (self.0[i >> 6] >> (i & 63)) & 1 == 1
    }
    pub fn add_u64(&self, v: u64) -> U256 {
        let mut n = self.0;
        let (s0, c0) = n[0].overflowing_add(v);
        n[0] = s0;
        let mut carry = c0 as u64;
        let mut i = 1;
        while carry != 0 && i < 4 {
            let (s, c) = n[i].overflowing_add(carry);
            n[i] = s;
            carry = c as u64;
            i += 1;
        }
        U256(n)
    }
    pub fn to_hex(&self) -> String {
        format!(
            "{:016x}{:016x}{:016x}{:016x}",
            self.0[3], self.0[2], self.0[1], self.0[0]
        )
    }

    pub fn from_hex(h: &str) -> U256 {
        let h = h.trim().trim_start_matches("0x").trim_start_matches("0X");
        let h = format!("{:0>64}", h);
        let mut n = [0u64; 4];
        for i in 0..4 {
            let off = (3 - i) * 16;
            n[i] = u64::from_str_radix(&h[off..off + 16], 16).unwrap_or(0);
        }
        U256(n)
    }
}


// n: bậc của nhóm secp256k1. LAMBDA: căn bậc ba của 1 mod n (ghép với BETA cho GLV).
pub const N: [u64; 4] = [
    0xBFD25E8CD0364141,
    0xBAAEDCE6AF48A03B,
    0xFFFFFFFFFFFFFFFE,
    0xFFFFFFFFFFFFFFFF,
];
pub const LAMBDA: [u64; 4] = [
    0xDF02967C1B23BD72,
    0x122E22EA20816678,
    0xA5261C028812645A,
    0x5363AD4CC05C30E0,
];

impl U256 {
    pub fn ge_n(&self) -> bool {
        for i in (0..4).rev() {
            if self.0[i] < N[i] {
                return false;
            }
            if self.0[i] > N[i] {
                return true;
            }
        }
        true
    }
    // self - N (mod 2^256, wrap). Gọi khi self >= N, hoặc khi có carry bit 256.
    pub fn sub_n(&self) -> U256 {
        let mut r = [0u64; 4];
        let mut borrow = 0i128;
        for i in 0..4 {
            let cur = self.0[i] as i128 - N[i] as i128 - borrow;
            if cur < 0 {
                r[i] = (cur + (1i128 << 64)) as u64;
                borrow = 1;
            } else {
                r[i] = cur as u64;
                borrow = 0;
            }
        }
        U256(r)
    }
    fn add_carry(&self, o: &U256) -> (U256, bool) {
        let mut r = [0u64; 4];
        let mut c: u128 = 0;
        for i in 0..4 {
            let cur = self.0[i] as u128 + o.0[i] as u128 + c;
            r[i] = cur as u64;
            c = cur >> 64;
        }
        (U256(r), c != 0)
    }
    // (self * o) mod n — Russian-peasant, self & o < n. Chỉ chạy lúc trúng nên không cần nhanh.
    pub fn mulmod_n(&self, o: &U256) -> U256 {
        let mut r = U256([0; 4]);
        for i in (0..256).rev() {
            let (d, c) = r.add_carry(&r); // 2r
            r = if c || d.ge_n() { d.sub_n() } else { d };
            if o.bit(i) {
                let (s, c2) = r.add_carry(self); // + self
                r = if c2 || s.ge_n() { s.sub_n() } else { s };
            }
        }
        r
    }
}
