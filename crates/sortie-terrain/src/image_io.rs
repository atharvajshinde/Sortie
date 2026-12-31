//! Single-channel PNG reading and writing for terrain rasters.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use crate::error::TerrainError;

/// A square or rectangular single-channel raster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GrayImage<T> {
    pub width: u32,
    pub height: u32,
    /// Row-major, first row first.
    pub pixels: Vec<T>,
}

/// Reads an 8-bit RGB or RGBA PNG into an [`crate::bake::RgbaRaster`].
pub(crate) fn read_rgba8(path: &Path) -> Result<crate::bake::RgbaRaster, TerrainError> {
    let (info, data) = decode(path)?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(TerrainError::image(
            path,
            format!("expected 8-bit image, found {:?}", info.bit_depth),
        ));
    }
    let texels = match info.color_type {
        png::ColorType::Rgba => data.as_chunks::<4>().0.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        other => {
            return Err(TerrainError::image(
                path,
                format!("expected RGB or RGBA image, found {other:?}"),
            ));
        }
    };
    Ok(crate::bake::RgbaRaster {
        width: info.width,
        height: info.height,
        texels,
    })
}

/// Reads an 8-bit greyscale PNG.
pub(crate) fn read_gray8(path: &Path) -> Result<GrayImage<u8>, TerrainError> {
    let (info, data) = decode(path)?;
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err(TerrainError::image(
            path,
            format!(
                "expected 8-bit greyscale, found {:?} {:?}",
                info.color_type, info.bit_depth
            ),
        ));
    }
    Ok(GrayImage {
        width: info.width,
        height: info.height,
        pixels: data,
    })
}

/// Reads a 16-bit greyscale PNG.
pub(crate) fn read_gray16(path: &Path) -> Result<GrayImage<u16>, TerrainError> {
    let (info, data) = decode(path)?;
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Sixteen {
        return Err(TerrainError::image(
            path,
            format!(
                "expected 16-bit greyscale, found {:?} {:?}",
                info.color_type, info.bit_depth
            ),
        ));
    }
    // PNG stores 16-bit samples big-endian.
    let pixels = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_be_bytes(*b))
        .collect();
    Ok(GrayImage {
        width: info.width,
        height: info.height,
        pixels,
    })
}

fn decode(path: &Path) -> Result<(png::OutputInfo, Vec<u8>), TerrainError> {
    let file = File::open(path).map_err(|e| TerrainError::io(path, e))?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    // Terrain rasters can be large; the default limit is 64 MiB.
    decoder.set_limits(png::Limits { bytes: 1 << 30 });
    let mut reader = decoder
        .read_info()
        .map_err(|e| TerrainError::image(path, e.to_string()))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| TerrainError::image(path, "image too large"))?;
    let mut buf = vec![0u8; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| TerrainError::image(path, e.to_string()))?;
    buf.truncate(info.buffer_size());
    Ok((info, buf))
}

/// Writes an 8-bit greyscale PNG, creating parent directories.
pub(crate) fn write_gray8(path: &Path, image: &GrayImage<u8>) -> Result<(), TerrainError> {
    encode(
        path,
        image.width,
        image.height,
        png::BitDepth::Eight,
        &image.pixels,
    )
}

/// Writes a 16-bit greyscale PNG, creating parent directories.
pub(crate) fn write_gray16(path: &Path, image: &GrayImage<u16>) -> Result<(), TerrainError> {
    let bytes: Vec<u8> = image.pixels.iter().flat_map(|v| v.to_be_bytes()).collect();
    encode(
        path,
        image.width,
        image.height,
        png::BitDepth::Sixteen,
        &bytes,
    )
}

fn encode(
    path: &Path,
    width: u32,
    height: u32,
    depth: png::BitDepth,
    data: &[u8],
) -> Result<(), TerrainError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| TerrainError::io(parent, e))?;
    }
    let file = File::create(path).map_err(|e| TerrainError::io(path, e))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(depth);
    // Committed rasters are written once and read often: compress hard. The
    // encoder's default per-row adaptive filter suits smooth terrain.
    encoder.set_compression(png::Compression::High);
    let err = |e: png::EncodingError| TerrainError::image(path, e.to_string());
    let mut writer = encoder.write_header().map_err(err)?;
    writer.write_image_data(data).map_err(err)?;
    writer.finish().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let dir = std::env::temp_dir().join(format!("sortie-terrain-io-{}", std::process::id()));
        let g8 = GrayImage {
            width: 3,
            height: 2,
            pixels: vec![0u8, 1, 2, 250, 254, 255],
        };
        let g16 = GrayImage {
            width: 2,
            height: 3,
            pixels: vec![0u16, 1, 256, 4000, 65_534, 65_535],
        };
        let p8 = dir.join("a.png");
        let p16 = dir.join("b.png");
        let ok = write_gray8(&p8, &g8).is_ok() && write_gray16(&p16, &g16).is_ok();
        let back8 = read_gray8(&p8).ok();
        let back16 = read_gray16(&p16).ok();
        let wrong = read_gray16(&p8).is_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ok);
        assert_eq!(back8, Some(g8));
        assert_eq!(back16, Some(g16));
        assert!(wrong, "8-bit file must not load as 16-bit");
    }
}
