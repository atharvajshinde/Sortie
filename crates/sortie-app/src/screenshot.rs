//! PNG output for captured frames.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use sortie_gl::RgbaImage;

/// Errors while writing a screenshot.
#[derive(Debug, thiserror::Error)]
pub enum ScreenshotError {
    #[error("cannot create {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("PNG encoding failed for {path}: {source}")]
    Encode {
        path: String,
        source: png::EncodingError,
    },
}

/// Writes `image` as an 8-bit RGB PNG (alpha is dropped; frames are opaque).
pub fn write_png(path: &Path, image: &RgbaImage) -> Result<(), ScreenshotError> {
    let display = path.display().to_string();
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|source| ScreenshotError::Io {
            path: display.clone(),
            source,
        })?;
    }
    let file = File::create(path).map_err(|source| ScreenshotError::Io {
        path: display.clone(),
        source,
    })?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let rgb: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| [px[0], px[1], px[2]])
        .collect();
    let encode_err = |source| ScreenshotError::Encode {
        path: display.clone(),
        source,
    };
    let mut writer = encoder.write_header().map_err(encode_err)?;
    writer.write_image_data(&rgb).map_err(encode_err)?;
    writer.finish().map_err(encode_err)?;
    Ok(())
}
