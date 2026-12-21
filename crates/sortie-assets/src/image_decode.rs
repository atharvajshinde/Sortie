//! Embedded image decoder (PNG via `png` 0.18).
//!
//! All baked Sortie `.glb` bundles embed PNG RGBA8 textures so we avoid
//! pulling unused codec crates (`docs/decisions.md`). If JPEG bytes are
//! detected, we return a descriptive [`AssetError::UnsupportedImageFormat`]
//! rather than panicking or silently dropping the texture.

use std::io::Cursor;

use crate::error::AssetError;
use crate::types::DecodedImage;

const MAX_IMAGE_DECODE_BYTES: usize = 128 * 1024 * 1024;

/// Decodes an embedded glTF image buffer into tightly packed 8-bit RGBA rows.
pub(crate) fn decode_embedded_image(
    label: &str,
    name: &str,
    mime_type: Option<&str>,
    bytes: &[u8],
) -> Result<DecodedImage, AssetError> {
    let is_png = mime_type == Some("image/png") || bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    if is_png {
        return decode_png(label, name, bytes);
    }

    let is_jpeg =
        mime_type == Some("image/jpeg") || (bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF]);
    let detected = if is_jpeg {
        "image/jpeg"
    } else {
        mime_type.unwrap_or("unknown")
    };
    Err(AssetError::UnsupportedImageFormat {
        label: label.to_owned(),
        image: name.to_owned(),
        mime_type: detected.to_owned(),
    })
}

fn decode_png(label: &str, name: &str, bytes: &[u8]) -> Result<DecodedImage, AssetError> {
    let err = |detail: String| AssetError::ImageDecode {
        label: label.to_owned(),
        image: name.to_owned(),
        detail,
    };

    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_limits(png::Limits {
        bytes: MAX_IMAGE_DECODE_BYTES,
    });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);

    let mut reader = decoder.read_info().map_err(|e| err(e.to_string()))?;
    let buf_len = reader
        .output_buffer_size()
        .ok_or_else(|| err("PNG output buffer size overflow".to_owned()))?;
    let mut raw = vec![0u8; buf_len];
    let info = reader
        .next_frame(&mut raw)
        .map_err(|e| err(e.to_string()))?;
    raw.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
            for &[r, g, b] in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
            for &g in &raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
            for &[g, a] in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[g, g, g, a]);
            }
            out
        }
        other => {
            return Err(err(format!("unexpected expanded PNG color type {other:?}")));
        }
    };

    let expected = info.width as usize * info.height as usize * 4;
    if rgba.len() != expected {
        return Err(err(format!(
            "decoded RGBA byte count {} != expected {expected}",
            rgba.len()
        )));
    }

    Ok(DecodedImage {
        name: name.to_owned(),
        width: info.width,
        height: info.height,
        rgba,
    })
}
