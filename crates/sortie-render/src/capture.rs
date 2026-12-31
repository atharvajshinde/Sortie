//! Frame capture: PNG files and golden-image comparison.
//!
//! Screenshots are written as 8-bit RGB PNGs (frames are opaque). Golden
//! comparisons use a per-pixel tolerance rather than exact equality, because
//! different drivers (hardware, llvmpipe, desktop GL vs GLES) round shading
//! maths slightly differently, mostly along anti-aliased edges.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use sortie_gl::RgbaImage;

/// Errors while reading or writing images.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    /// A filesystem failure.
    #[error("{path}: {source}")]
    Io {
        /// File concerned.
        path: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// PNG encoding failed.
    #[error("PNG encoding failed for {path}: {source}")]
    Encode {
        /// File concerned.
        path: String,
        /// Underlying error.
        source: png::EncodingError,
    },
    /// PNG decoding failed or the file is not 8-bit RGB/RGBA.
    #[error("cannot decode {path}: {message}")]
    Decode {
        /// File concerned.
        path: String,
        /// What went wrong.
        message: String,
    },
}

/// Writes `image` as an 8-bit RGB PNG (alpha is dropped), creating parent
/// directories as needed.
pub fn write_png(path: &Path, image: &RgbaImage) -> Result<(), CaptureError> {
    write(path, image, png::Compression::Balanced)
}

/// The same pixels in a bigger file, written many times faster.
pub fn write_png_fast(path: &Path, image: &RgbaImage) -> Result<(), CaptureError> {
    write(path, image, png::Compression::Fastest)
}

fn write(path: &Path, image: &RgbaImage, pack: png::Compression) -> Result<(), CaptureError> {
    let display = path.display().to_string();
    let io_err = |source| CaptureError::Io {
        path: display.clone(),
        source,
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io_err)?;
    }
    let file = File::create(path).map_err(io_err)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(pack);
    let rgb: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| [px[0], px[1], px[2]])
        .collect();
    let encode_err = |source| CaptureError::Encode {
        path: display.clone(),
        source,
    };
    let mut writer = encoder.write_header().map_err(encode_err)?;
    writer.write_image_data(&rgb).map_err(encode_err)?;
    writer.finish().map_err(encode_err)?;
    Ok(())
}

/// Reads an 8-bit RGB or RGBA PNG; alpha is forced opaque.
pub fn read_png(path: &Path) -> Result<RgbaImage, CaptureError> {
    let display = path.display().to_string();
    let decode_err = |message: String| CaptureError::Decode {
        path: display.clone(),
        message,
    };
    let file = File::open(path).map_err(|source| CaptureError::Io {
        path: display.clone(),
        source,
    })?;
    let mut reader = png::Decoder::new(BufReader::new(file))
        .read_info()
        .map_err(|e| decode_err(e.to_string()))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| decode_err("image too large".to_owned()))?;
    let mut buf = vec![0u8; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| decode_err(e.to_string()))?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(decode_err(format!(
            "bit depth {:?}, expected 8",
            info.bit_depth
        )));
    }
    let data = &buf[..info.buffer_size()];
    let pixels: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Rgba => data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => {
            return Err(decode_err(format!(
                "colour type {other:?}, expected RGB(A)"
            )));
        }
    };
    Ok(RgbaImage {
        width: info.width,
        height: info.height,
        pixels,
    })
}

/// Per-pixel difference statistics between two images of the same size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageDiff {
    /// Largest difference of any channel of any pixel, 0 to 255.
    pub max_channel: u8,
    /// Mean absolute difference over all RGB channels, 0 to 255.
    pub mean_channel: f64,
    /// Fraction of pixels whose largest channel difference exceeds the
    /// tolerance's per-pixel threshold.
    pub outlier_fraction: f64,
}

/// What counts as "the same image".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tolerance {
    /// A pixel is an outlier when any channel differs by more than this.
    pub pixel_threshold: u8,
    /// Maximum allowed fraction of outlier pixels.
    pub max_outlier_fraction: f64,
    /// Maximum allowed mean channel difference.
    pub max_mean_channel: f64,
}

impl Tolerance {
    /// Default for cross-driver golden images: shading may differ by a few
    /// levels everywhere (dither and rounding are ±1–2), and edges may
    /// differ more on up to 0.5% of the pixels.
    pub const CROSS_DRIVER: Self = Self {
        pixel_threshold: 8,
        max_outlier_fraction: 0.005,
        max_mean_channel: 1.0,
    };

    /// The same for a frame full of open sea. Its glitter follows slopes as
    /// small as a pixel, and versions of Mesa filter those a little apart.
    pub const CROSS_DRIVER_SEA: Self = Self {
        max_outlier_fraction: 0.02,
        ..Self::CROSS_DRIVER
    };
}

impl ImageDiff {
    /// Whether the difference is within `tol`.
    pub fn within(&self, tol: &Tolerance) -> bool {
        self.outlier_fraction <= tol.max_outlier_fraction
            && self.mean_channel <= tol.max_mean_channel
    }
}

/// Compares two images; `None` if their sizes differ. Also returns a
/// visualisation of the difference (amplified 8x, outliers in magenta).
pub fn compare(a: &RgbaImage, b: &RgbaImage, tol: &Tolerance) -> Option<(ImageDiff, RgbaImage)> {
    if a.width != b.width || a.height != b.height || a.pixels.len() != b.pixels.len() {
        return None;
    }
    let mut max_channel = 0u8;
    let mut sum = 0u64;
    let mut outliers = 0usize;
    let mut vis = Vec::with_capacity(a.pixels.len());
    for (pa, pb) in a
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels.as_chunks::<4>().0)
    {
        let d = [0, 1, 2].map(|i| pa[i].abs_diff(pb[i]));
        let m = d[0].max(d[1]).max(d[2]);
        max_channel = max_channel.max(m);
        sum += d.iter().map(|&x| u64::from(x)).sum::<u64>();
        if m > tol.pixel_threshold {
            outliers += 1;
            vis.extend_from_slice(&[255, 0, 255, 255]);
        } else {
            vis.extend(d.map(|x| x.saturating_mul(8)));
            vis.push(255);
        }
    }
    let pixel_count = (a.pixels.len() / 4).max(1);
    let diff = ImageDiff {
        max_channel,
        mean_channel: sum as f64 / (pixel_count * 3) as f64,
        outlier_fraction: outliers as f64 / pixel_count as f64,
    };
    let image = RgbaImage {
        width: a.width,
        height: a.height,
        pixels: vis,
    };
    Some((diff, image))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 3]) -> RgbaImage {
        RgbaImage {
            width: w,
            height: h,
            pixels: (0..w * h).flat_map(|_| [c[0], c[1], c[2], 255]).collect(),
        }
    }

    #[test]
    fn identical_images_match_exactly() {
        let a = solid(4, 3, [10, 20, 30]);
        let Some((d, _)) = compare(&a, &a, &Tolerance::CROSS_DRIVER) else {
            panic!("same size");
        };
        assert_eq!(d.max_channel, 0);
        assert_eq!(d.mean_channel, 0.0);
        assert!(d.within(&Tolerance::CROSS_DRIVER));
    }

    #[test]
    fn small_uniform_shift_passes_large_one_fails() {
        let a = solid(10, 10, [100, 100, 100]);
        let near = solid(10, 10, [101, 99, 100]);
        let far = solid(10, 10, [130, 100, 100]);
        let tol = Tolerance::CROSS_DRIVER;
        let Some((d, _)) = compare(&a, &near, &tol) else {
            panic!("same size");
        };
        assert!(d.within(&tol), "{d:?}");
        let Some((d, vis)) = compare(&a, &far, &tol) else {
            panic!("same size");
        };
        assert_eq!(d.outlier_fraction, 1.0);
        assert!(!d.within(&tol));
        assert_eq!(&vis.pixels[0..4], &[255, 0, 255, 255]);
    }

    #[test]
    fn size_mismatch_is_reported() {
        let a = solid(2, 2, [0; 3]);
        let b = solid(2, 3, [0; 3]);
        assert!(compare(&a, &b, &Tolerance::CROSS_DRIVER).is_none());
    }

    #[test]
    fn png_round_trip() {
        let dir = std::env::temp_dir().join(format!("sortie-capture-{}", std::process::id()));
        let path = dir.join("img.png");
        let mut img = solid(5, 4, [1, 2, 3]);
        img.pixels[4..8].copy_from_slice(&[200, 100, 50, 255]);
        let Ok(()) = write_png(&path, &img) else {
            panic!("write failed");
        };
        let back = read_png(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back.ok(), Some(img));
    }
}
