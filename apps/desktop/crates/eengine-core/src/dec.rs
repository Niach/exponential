//! Decimal fixed point (spec A5.2, `express-values.json` `decimalCases`):
//! a mantissa below 10^38 in magnitude and a scale 0..=18. `*` and `/`
//! go through exact 256-bit intermediates, so the result is the
//! mathematically defined one, rounded HALF_UP (ties away from zero) where
//! the rules say so, or `Overflow`.

use alloc::string::String;
use core::cmp::Ordering;

pub const MAX_SCALE: u8 = 18;
/// 10^38: every mantissa is strictly below it in magnitude.
pub const LIMIT: u128 = 100_000_000_000_000_000_000_000_000_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecError {
    Overflow,
    DivisionByZero,
    Parse,
}

/// A decimal: `mantissa / 10^scale`. The scale is part of the value
/// (`2.50` and `2.5` are equal numbers but different texts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Dec {
    pub mantissa: i128,
    pub scale: u8,
}

const fn pow10(n: u32) -> u128 {
    let mut r: u128 = 1;
    let mut i = 0;
    while i < n {
        r *= 10;
        i += 1;
    }
    r
}

/// An unsigned 256-bit integer, little-endian u64 limbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct U256([u64; 4]);

impl U256 {
    const ZERO: U256 = U256([0; 4]);
    fn from_u128(v: u128) -> U256 {
        U256([v as u64, (v >> 64) as u64, 0, 0])
    }
    fn mul_u128(a: u128, b: u128) -> U256 {
        let al = [a as u64, (a >> 64) as u64];
        let bl = [b as u64, (b >> 64) as u64];
        let mut out = [0u64; 4];
        for (i, &x) in al.iter().enumerate() {
            let mut carry: u128 = 0;
            for (j, &y) in bl.iter().enumerate() {
                let cur = out[i + j] as u128 + (x as u128) * (y as u128) + carry;
                out[i + j] = cur as u64;
                carry = cur >> 64;
            }
            let mut k = i + 2;
            while carry != 0 && k < 4 {
                let cur = out[k] as u128 + carry;
                out[k] = cur as u64;
                carry = cur >> 64;
                k += 1;
            }
        }
        U256(out)
    }
    /// `self * m` for a small multiplier; `None` past 256 bits.
    fn mul_small(self, m: u128) -> Option<U256> {
        // m < 2^64 in every call (a power of ten up to 10^19 at a time).
        let m = u64::try_from(m).ok()?;
        let mut out = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let cur = (self.0[i] as u128) * (m as u128) + carry;
            out[i] = cur as u64;
            carry = cur >> 64;
        }
        if carry != 0 {
            return None;
        }
        Some(U256(out))
    }
    fn mul_pow10(self, mut n: u32) -> Option<U256> {
        let mut v = self;
        while n > 0 {
            let step = if n > 19 { 19 } else { n };
            v = v.mul_small(pow10(step))?;
            n -= step;
        }
        Some(v)
    }
    fn is_zero(&self) -> bool {
        self.0 == [0; 4]
    }
    fn bit(&self, i: u32) -> bool {
        (self.0[(i / 64) as usize] >> (i % 64)) & 1 == 1
    }
    fn shl1(self) -> U256 {
        let mut out = [0u64; 4];
        let mut carry = 0u64;
        for i in 0..4 {
            out[i] = (self.0[i] << 1) | carry;
            carry = self.0[i] >> 63;
        }
        U256(out)
    }
    fn cmp(&self, o: &U256) -> Ordering {
        for i in (0..4).rev() {
            match self.0[i].cmp(&o.0[i]) {
                Ordering::Equal => continue,
                x => return x,
            }
        }
        Ordering::Equal
    }
    fn sub(self, o: U256) -> U256 {
        let mut out = [0u64; 4];
        let mut borrow = 0u64;
        for i in 0..4 {
            let (d1, b1) = self.0[i].overflowing_sub(o.0[i]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            out[i] = d2;
            borrow = (b1 || b2) as u64;
        }
        U256(out)
    }
    /// Long division; `d` is never zero.
    fn div_rem(self, d: U256) -> (U256, U256) {
        let mut q = U256::ZERO;
        let mut r = U256::ZERO;
        for i in (0..256u32).rev() {
            r = r.shl1();
            if self.bit(i) {
                r.0[0] |= 1;
            }
            if r.cmp(&d) != Ordering::Less {
                r = r.sub(d);
                q.0[(i / 64) as usize] |= 1 << (i % 64);
            }
        }
        (q, r)
    }
    fn to_u128(self) -> Option<u128> {
        if self.0[2] != 0 || self.0[3] != 0 {
            return None;
        }
        Some(self.0[0] as u128 | ((self.0[1] as u128) << 64))
    }
}

/// `n / d` rounded HALF_UP, for non-negative values.
fn div_half_up(n: U256, d: U256) -> U256 {
    let (q, r) = n.div_rem(d);
    // 2r >= d  <=>  round up (r < d < 2^255, so 2r cannot overflow past 256 bits)
    if r.shl1().cmp(&d) != Ordering::Less {
        add_one(q)
    } else {
        q
    }
}

fn add256(a: U256, b: U256) -> Option<U256> {
    let mut out = [0u64; 4];
    let mut carry = 0u128;
    for i in 0..4 {
        let cur = a.0[i] as u128 + b.0[i] as u128 + carry;
        out[i] = cur as u64;
        carry = cur >> 64;
    }
    if carry != 0 {
        return None;
    }
    Some(U256(out))
}

fn add_one(v: U256) -> U256 {
    let mut out = v.0;
    for limb in out.iter_mut() {
        let (s, c) = limb.overflowing_add(1);
        *limb = s;
        if !c {
            break;
        }
    }
    U256(out)
}

fn signed(neg: bool, mag: U256, scale: u8) -> Result<Dec, DecError> {
    let m = mag.to_u128().filter(|m| *m < LIMIT).ok_or(DecError::Overflow)?;
    let m = m as i128; // m < 10^38 < 2^127
    Ok(Dec { mantissa: if neg { -m } else { m }, scale })
}

impl Dec {
    pub const ZERO: Dec = Dec { mantissa: 0, scale: 0 };

    pub fn new(mantissa: i128, scale: u8) -> Result<Dec, DecError> {
        if scale > MAX_SCALE || mantissa.unsigned_abs() >= LIMIT {
            return Err(DecError::Overflow);
        }
        Ok(Dec { mantissa, scale })
    }

    pub fn from_int(v: i64) -> Dec {
        Dec { mantissa: v as i128, scale: 0 }
    }

    /// The JSON form: `-?(0|[1-9][0-9]*)(\.[0-9]{1,18})?`.
    pub fn parse(s: &str) -> Result<Dec, DecError> {
        let (neg, body) = match s.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, s),
        };
        let (int, frac) = match body.split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (body, None),
        };
        let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        if !digits(int) || (int.len() > 1 && int.starts_with('0')) {
            return Err(DecError::Parse);
        }
        if let Some(f) = frac {
            if !digits(f) || f.len() > MAX_SCALE as usize {
                return Err(DecError::Parse);
            }
        }
        let frac = frac.unwrap_or("");
        if int.len() + frac.len() > 38 {
            return Err(DecError::Overflow);
        }
        let mut m: u128 = 0;
        for b in int.bytes().chain(frac.bytes()) {
            m = m * 10 + (b - b'0') as u128;
        }
        signed(neg && m != 0, U256::from_u128(m), frac.len() as u8)
    }

    fn mag(&self) -> u128 {
        self.mantissa.unsigned_abs()
    }

    /// The mantissa at a larger (or equal) scale.
    fn widened(&self, scale: u8) -> Result<i128, DecError> {
        let f = pow10((scale - self.scale) as u32) as i128;
        self.mantissa.checked_mul(f).ok_or(DecError::Overflow)
    }

    pub fn add(self, o: Dec) -> Result<Dec, DecError> {
        let s = self.scale.max(o.scale);
        // Through 256 bits: a widened operand may pass i128 while the sum fits.
        let a = U256::from_u128(self.mag()).mul_pow10((s - self.scale) as u32).ok_or(DecError::Overflow)?;
        let b = U256::from_u128(o.mag()).mul_pow10((s - o.scale) as u32).ok_or(DecError::Overflow)?;
        let (an, bn) = (self.mantissa < 0, o.mantissa < 0);
        let (neg, mag) = if an == bn {
            let sum = add256(a, b).ok_or(DecError::Overflow)?;
            (an, sum)
        } else if a.cmp(&b) != Ordering::Less {
            (an, a.sub(b))
        } else {
            (bn, b.sub(a))
        };
        signed(neg && !mag.is_zero(), mag, s)
    }

    pub fn sub(self, o: Dec) -> Result<Dec, DecError> {
        self.add(o.neg())
    }

    pub fn neg(self) -> Dec {
        Dec { mantissa: -self.mantissa, scale: self.scale }
    }

    pub fn mul(self, o: Dec) -> Result<Dec, DecError> {
        let neg = (self.mantissa < 0) != (o.mantissa < 0);
        let prod = U256::mul_u128(self.mag(), o.mag());
        let s = self.scale as u32 + o.scale as u32;
        let (mag, scale) = if s > MAX_SCALE as u32 {
            (div_half_up(prod, U256::from_u128(pow10(s - MAX_SCALE as u32))), MAX_SCALE)
        } else {
            (prod, s as u8)
        };
        signed(neg && !mag.is_zero(), mag, scale)
    }

    pub fn div(self, o: Dec) -> Result<Dec, DecError> {
        if o.mantissa == 0 {
            return Err(DecError::DivisionByZero);
        }
        let neg = (self.mantissa < 0) != (o.mantissa < 0);
        // (a / 10^sa) / (b / 10^sb) at scale 18 = a * 10^(18 + sb) / (b * 10^sa)
        let num = U256::from_u128(self.mag()).mul_pow10(MAX_SCALE as u32 + o.scale as u32).ok_or(DecError::Overflow)?;
        let den = U256::from_u128(o.mag()).mul_pow10(self.scale as u32).ok_or(DecError::Overflow)?;
        let mut q = div_half_up(num, den);
        let mut scale = MAX_SCALE;
        let floor = self.scale.max(o.scale);
        let ten = U256::from_u128(10);
        while scale > floor {
            let (d, r) = q.div_rem(ten);
            if !r.is_zero() {
                break;
            }
            q = d;
            scale -= 1;
        }
        signed(neg && !q.is_zero(), q, scale)
    }

    /// HALF_UP (ties away from zero) to exactly `n` decimals.
    pub fn round(self, n: u8) -> Result<Dec, DecError> {
        if n > MAX_SCALE {
            return Err(DecError::Overflow);
        }
        if n >= self.scale {
            return Dec::new(self.widened(n)?, n);
        }
        let d = pow10((self.scale - n) as u32);
        let (q, r) = (self.mag() / d, self.mag() % d);
        let q = if r >= d - r { q + 1 } else { q };
        signed(self.mantissa < 0 && q != 0, U256::from_u128(q), n)
    }

    /// Toward negative infinity, scale 0.
    pub fn floor(self) -> Result<Dec, DecError> {
        let d = pow10(self.scale as u32) as i128;
        Dec::new(self.mantissa.div_euclid(d), 0)
    }

    pub fn ceil(self) -> Result<Dec, DecError> {
        Ok(self.neg().floor()?.neg())
    }

    pub fn abs(self) -> Dec {
        Dec { mantissa: self.mantissa.abs(), scale: self.scale }
    }

    /// Numeric order across scales.
    pub fn cmp_num(&self, o: &Dec) -> Ordering {
        let s = self.scale.max(o.scale);
        // widening cannot overflow i128 for a 10^38 mantissa times 10^18? It can:
        // compare through 256 bits instead.
        let a = U256::from_u128(self.mag()).mul_pow10((s - self.scale) as u32);
        let b = U256::from_u128(o.mag()).mul_pow10((s - o.scale) as u32);
        let (a, b) = match (a, b) {
            (Some(a), Some(b)) => (a, b),
            _ => return Ordering::Equal, // unreachable: 10^38 * 10^18 < 2^256
        };
        match (self.mantissa < 0, o.mantissa < 0) {
            (false, true) => {
                if a.is_zero() && b.is_zero() {
                    Ordering::Equal
                } else {
                    Ordering::Greater
                }
            }
            (true, false) => {
                if a.is_zero() && b.is_zero() {
                    Ordering::Equal
                } else {
                    Ordering::Less
                }
            }
            (false, false) => a.cmp(&b),
            (true, true) => b.cmp(&a),
        }
    }

    /// An Int when the value has no fraction (`fraction` otherwise).
    pub fn to_int(self) -> Option<i64> {
        let d = pow10(self.scale as u32) as i128;
        if self.mantissa % d != 0 {
            return None;
        }
        i64::try_from(self.mantissa / d).ok()
    }

    pub fn is_integral(&self) -> bool {
        self.mantissa % (pow10(self.scale as u32) as i128) == 0
    }

    /// Exactly `scale` decimals, `-` for negatives, never `-0`.
    pub fn to_text(&self) -> String {
        let mut digits = alloc::format!("{}", self.mag());
        let sc = self.scale as usize;
        while digits.len() < sc + 1 {
            digits.insert(0, '0');
        }
        let mut out = String::new();
        if self.mantissa < 0 {
            out.push('-');
        }
        if sc == 0 {
            out.push_str(&digits);
        } else {
            let (a, b) = digits.split_at(digits.len() - sc);
            out.push_str(a);
            out.push('.');
            out.push_str(b);
        }
        out
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    fn any_dec() -> Dec {
        let m: i128 = kani::any();
        let s: u8 = kani::any();
        kani::assume(m.unsigned_abs() < LIMIT && s <= MAX_SCALE);
        Dec { mantissa: m, scale: s }
    }

    #[kani::proof]
    fn add_never_panics() {
        let _ = any_dec().add(any_dec());
    }

    #[kani::proof]
    fn round_never_panics() {
        let n: u8 = kani::any();
        let _ = any_dec().round(n);
    }

    #[kani::proof]
    fn floor_never_panics() {
        let _ = any_dec().floor();
    }

    #[kani::proof]
    #[kani::unwind(260)]
    fn mul_never_panics() {
        let _ = any_dec().mul(any_dec());
    }
}
