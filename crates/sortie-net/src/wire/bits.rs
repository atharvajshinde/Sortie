//! Little-endian bit packing with explicit widths. Nothing here panics on
//! received data, and nothing is allocated from a length the peer sent
//! without checking it first.

use super::WireError;

/// Appends fields of 1 to 64 bits to a byte buffer.
#[derive(Debug, Clone, Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bit_len: usize,
}

impl BitWriter {
    /// An empty writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes the lowest `bits` bits of `value`.
    pub fn uint(&mut self, value: u64, bits: u32) {
        debug_assert!((1..=64).contains(&bits));
        debug_assert!(
            bits == 64 || value >> bits == 0,
            "{value} needs more than {bits} bits"
        );
        for i in 0..bits {
            let at = self.bit_len % 8;
            if at == 0 {
                self.bytes.push(0);
            }
            if (value >> i) & 1 == 1
                && let Some(last) = self.bytes.last_mut()
            {
                *last |= 1 << at;
            }
            self.bit_len += 1;
        }
    }

    /// Writes one bit.
    pub fn flag(&mut self, value: bool) {
        self.uint(u64::from(value), 1);
    }

    /// Writes the exact bits of an `f32`.
    pub fn f32(&mut self, value: f32) {
        self.uint(u64::from(value.to_bits()), 32);
    }

    /// Writes the exact bits of an `f64`.
    pub fn f64(&mut self, value: f64) {
        self.uint(value.to_bits(), 64);
    }

    /// Writes a UTF-8 string of at most `max` bytes, cut at a character
    /// boundary if it is longer.
    pub fn text(&mut self, text: &str, max: u8) {
        let mut end = text.len().min(usize::from(max));
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.uint(end as u64, 8);
        for b in &text.as_bytes()[..end] {
            self.uint(u64::from(*b), 8);
        }
    }

    /// Writes whole bytes, without a length.
    pub fn raw(&mut self, data: &[u8]) {
        for b in data {
            self.uint(u64::from(*b), 8);
        }
    }

    /// Bits written so far.
    pub fn bit_len(&self) -> usize {
        self.bit_len
    }

    /// Bytes needed for what was written so far.
    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    /// The finished bytes; the last one is padded with zero bits.
    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// Reads fields in the order a [`BitWriter`] wrote them.
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    bytes: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    /// Reads from the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bit: 0 }
    }

    /// Bits not read yet, including padding.
    pub fn bits_left(&self) -> usize {
        self.bytes.len() * 8 - self.bit
    }

    /// Reads an unsigned field.
    pub fn uint(&mut self, bits: u32) -> Result<u64, WireError> {
        if self.bits_left() < bits as usize {
            return Err(WireError::Truncated);
        }
        let mut value = 0u64;
        for i in 0..bits {
            let byte = self.bytes[self.bit / 8];
            value |= u64::from((byte >> (self.bit % 8)) & 1) << i;
            self.bit += 1;
        }
        Ok(value)
    }

    /// Reads a field of up to 8 bits.
    pub fn u8(&mut self, bits: u32) -> Result<u8, WireError> {
        u8::try_from(self.uint(bits.min(8))?).map_err(|_| WireError::Invalid("u8"))
    }

    /// Reads a field of up to 16 bits.
    pub fn u16(&mut self, bits: u32) -> Result<u16, WireError> {
        u16::try_from(self.uint(bits.min(16))?).map_err(|_| WireError::Invalid("u16"))
    }

    /// Reads a field of up to 32 bits.
    pub fn u32(&mut self, bits: u32) -> Result<u32, WireError> {
        u32::try_from(self.uint(bits.min(32))?).map_err(|_| WireError::Invalid("u32"))
    }

    /// Reads one bit.
    pub fn flag(&mut self) -> Result<bool, WireError> {
        Ok(self.uint(1)? == 1)
    }

    /// Reads an `f32` and refuses infinities and NaN.
    pub fn f32(&mut self) -> Result<f32, WireError> {
        let v = f32::from_bits(self.u32(32)?);
        if v.is_finite() {
            Ok(v)
        } else {
            Err(WireError::Invalid("f32"))
        }
    }

    /// Reads an `f64` and refuses infinities and NaN.
    pub fn f64(&mut self) -> Result<f64, WireError> {
        let v = f64::from_bits(self.uint(64)?);
        if v.is_finite() {
            Ok(v)
        } else {
            Err(WireError::Invalid("f64"))
        }
    }

    /// Reads a string of at most `max` bytes.
    pub fn text(&mut self, max: u8) -> Result<String, WireError> {
        let len = self.u8(8)?;
        if len > max {
            return Err(WireError::Invalid("text length"));
        }
        let bytes = self.raw(usize::from(len))?;
        String::from_utf8(bytes).map_err(|_| WireError::Invalid("text"))
    }

    /// Reads `len` whole bytes.
    pub fn raw(&mut self, len: usize) -> Result<Vec<u8>, WireError> {
        if self.bits_left() < len.saturating_mul(8) {
            return Err(WireError::Truncated);
        }
        (0..len).map(|_| self.u8(8)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::rng::SplitMix64;

    #[test]
    fn fields_of_every_width_survive() {
        let mut rng = SplitMix64::new(7);
        let fields: Vec<(u64, u32)> = (0..2_000)
            .map(|i| {
                let bits = i % 64 + 1;
                (rng.next_u64() >> (64 - bits), bits)
            })
            .collect();
        let mut w = BitWriter::new();
        for (v, b) in &fields {
            w.uint(*v, *b);
        }
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        for (v, b) in &fields {
            assert_eq!(r.uint(*b), Ok(*v));
        }
        assert!(r.bits_left() < 8);
        assert_eq!(r.uint(8), Err(WireError::Truncated));
    }

    #[test]
    fn long_text_is_cut_between_characters() {
        let mut w = BitWriter::new();
        w.text("aé", 2);
        let bytes = w.finish();
        assert_eq!(BitReader::new(&bytes).text(2), Ok("a".to_owned()));
    }

    #[test]
    fn a_length_longer_than_the_packet_is_refused() {
        let bytes = [200u8, 1, 2];
        assert_eq!(BitReader::new(&bytes).text(255), Err(WireError::Truncated));
        assert_eq!(
            BitReader::new(&bytes).text(20),
            Err(WireError::Invalid("text length"))
        );
        assert_eq!(
            BitReader::new(&bytes).raw(usize::MAX),
            Err(WireError::Truncated)
        );
    }

    #[test]
    fn numbers_that_are_not_finite_are_refused() {
        let mut w = BitWriter::new();
        w.f64(f64::NAN);
        w.f32(f32::INFINITY);
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        assert!(r.f64().is_err());
        assert!(r.f32().is_err());
    }
}
