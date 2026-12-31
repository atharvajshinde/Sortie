//! Colour types and conversions.
//!
//! Palettes are authored in 8-bit sRGB (what artists pick and what the art
//! bible lists). All shading math happens in linear light, and shaders encode
//! back to sRGB on output.

/// An 8-bit sRGB colour as authored in palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Srgb8(pub [u8; 3]);

impl Srgb8 {
    /// Creates a colour from 8-bit sRGB channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b])
    }

    /// Converts to linear-light RGB using the exact sRGB transfer function.
    pub fn to_linear(self) -> [f32; 3] {
        self.0.map(|c| srgb_to_linear(f32::from(c) / 255.0))
    }
}

/// An 8-bit sRGB colour with straight (non-premultiplied) alpha, used for
/// overlay vertices where blending happens directly in the display encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba8(pub [u8; 4]);

impl Rgba8 {
    /// Creates a colour from 8-bit channels.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }
}

/// sRGB electro-optical transfer function (IEC 61966-2-1), one channel.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Inverse of [`srgb_to_linear`].
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_function_endpoints() {
        assert_eq!(srgb_to_linear(0.0), 0.0);
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
        assert!((linear_to_srgb(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn mid_grey_reference() {
        // sRGB 0.5 is about 21.4% linear reflectance.
        assert!((srgb_to_linear(0.5) - 0.214_04).abs() < 1e-4);
    }

    #[test]
    fn round_trip_all_8bit_values() {
        for v in 0..=255u8 {
            let c = f32::from(v) / 255.0;
            let back = linear_to_srgb(srgb_to_linear(c));
            assert!((back - c).abs() < 1e-5, "value {v}");
        }
    }

    #[test]
    fn srgb8_to_linear_channels() {
        let lin = Srgb8::new(255, 0, 128).to_linear();
        assert!((lin[0] - 1.0).abs() < 1e-6);
        assert_eq!(lin[1], 0.0);
        assert!((lin[2] - srgb_to_linear(128.0 / 255.0)).abs() < 1e-6);
    }
}
