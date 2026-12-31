//! Quantisers: numbers on a fixed grid in a fixed number of bits. Values
//! outside the range are clamped; NaN becomes zero.

use glam::{DQuat, DVec3};

use super::WireError;
use super::bits::{BitReader, BitWriter};

/// A signed number stored as a whole count of `1 / per_unit`.
#[derive(Debug, Clone, Copy)]
pub struct Signed {
    /// Width in bits, sign included.
    pub bits: u32,
    /// Grid steps in one unit.
    pub per_unit: f64,
}

impl Signed {
    /// Largest value it can hold.
    pub fn max(self) -> f64 {
        self.max_count() as f64 / self.per_unit
    }

    /// Largest rounding error inside the range.
    pub fn error(self) -> f64 {
        0.5 / self.per_unit
    }

    fn max_count(self) -> i64 {
        (1 << (self.bits - 1)) - 1
    }

    /// Writes `v`.
    pub fn write(self, w: &mut BitWriter, v: f64) {
        let max = self.max_count();
        let count = if v.is_nan() {
            0
        } else {
            ((v * self.per_unit).round() as i64).clamp(-max, max)
        };
        w.uint((count + max) as u64, self.bits);
    }

    /// Reads a value.
    pub fn read(self, r: &mut BitReader<'_>) -> Result<f64, WireError> {
        let count = r.uint(self.bits)? as i64 - self.max_count();
        Ok(count as f64 / self.per_unit)
    }

    /// Writes three values.
    pub fn write3(self, w: &mut BitWriter, v: DVec3) {
        for c in v.to_array() {
            self.write(w, c);
        }
    }

    /// Reads three values.
    pub fn read3(self, r: &mut BitReader<'_>) -> Result<DVec3, WireError> {
        Ok(DVec3::new(self.read(r)?, self.read(r)?, self.read(r)?))
    }
}

/// Writes a fraction from 0 to 1 with both ends exact.
pub fn write_unit(w: &mut BitWriter, v: f64, bits: u32) {
    let max = ((1u64 << bits) - 1) as f64;
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    w.uint((v * max).round() as u64, bits);
}

/// Reads a fraction written by [`write_unit`].
pub fn read_unit(r: &mut BitReader<'_>, bits: u32) -> Result<f64, WireError> {
    Ok(r.uint(bits)? as f64 / ((1u64 << bits) - 1) as f64)
}

/// Bits for each of the three stored components of an attitude.
const ATT_BITS: u32 = 13;

/// Writes an attitude as its three smallest components. The largest follows
/// from the unit length.
pub fn write_att(w: &mut BitWriter, q: DQuat) {
    let q = if q.is_finite() && q.length_squared() > 1e-6 {
        q.normalize().to_array()
    } else {
        DQuat::IDENTITY.to_array()
    };
    let mut big = 0;
    for i in 1..4 {
        if q[i].abs() > q[big].abs() {
            big = i;
        }
    }
    let sign = if q[big] < 0.0 { -1.0 } else { 1.0 };
    w.uint(big as u64, 2);
    for (i, c) in q.iter().enumerate() {
        if i != big {
            write_unit(
                w,
                c * sign * std::f64::consts::FRAC_1_SQRT_2 + 0.5,
                ATT_BITS,
            );
        }
    }
}

/// Reads an attitude written by [`write_att`].
pub fn read_att(r: &mut BitReader<'_>) -> Result<DQuat, WireError> {
    let big = r.uint(2)? as usize;
    let mut q = [0.0; 4];
    let mut sum = 0.0;
    for (i, c) in q.iter_mut().enumerate() {
        if i != big {
            *c = (read_unit(r, ATT_BITS)? - 0.5) * std::f64::consts::SQRT_2;
            sum += *c * *c;
        }
    }
    q[big] = (1.0 - sum).max(0.0).sqrt();
    let q = DQuat::from_array(q);
    if q.length_squared() < 1e-6 {
        return Err(WireError::Invalid("attitude"));
    }
    Ok(q.normalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::rng::SplitMix64;

    #[test]
    fn signed_values_stay_within_the_stated_error() {
        let q = Signed {
            bits: 24,
            per_unit: 64.0,
        };
        let mut rng = SplitMix64::new(3);
        for _ in 0..5_000 {
            let v = rng.range_f64(-q.max(), q.max());
            let mut w = BitWriter::new();
            q.write(&mut w, v);
            let bytes = w.finish();
            let back = q.read(&mut BitReader::new(&bytes)).expect("reads");
            assert!((back - v).abs() <= q.error() + 1e-9);
        }
        for (v, want) in [(1e12, q.max()), (-1e12, -q.max()), (f64::NAN, 0.0)] {
            let mut w = BitWriter::new();
            q.write(&mut w, v);
            let bytes = w.finish();
            assert_eq!(q.read(&mut BitReader::new(&bytes)), Ok(want));
        }
    }

    #[test]
    fn attitudes_stay_within_0_03_degrees() {
        let mut rng = SplitMix64::new(11);
        for _ in 0..5_000 {
            let mut c = || rng.range_f64(-1.0, 1.0);
            let q = DQuat::from_xyzw(c(), c(), c(), c());
            if q.length_squared() < 0.01 {
                continue;
            }
            let q = q.normalize();
            let mut w = BitWriter::new();
            write_att(&mut w, q);
            let bytes = w.finish();
            let back = read_att(&mut BitReader::new(&bytes)).expect("reads");
            let err = 2.0 * q.dot(back).abs().min(1.0).acos();
            assert!(err.to_degrees() < 0.03, "{err}");
        }
    }

    #[test]
    fn fractions_keep_their_ends() {
        for v in [0.0, 1.0] {
            let mut w = BitWriter::new();
            write_unit(&mut w, v, 4);
            let bytes = w.finish();
            assert_eq!(read_unit(&mut BitReader::new(&bytes), 4), Ok(v));
        }
    }
}
