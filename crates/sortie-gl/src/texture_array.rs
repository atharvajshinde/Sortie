//! Arrays of equal textures behind one binding: tiling ground materials, and
//! places for tiles that come and go.

use glow::HasContext;

use crate::compressed::{CompressedFormat, full_chain_len};
use crate::context::Gl;
use crate::error::{GlError, to_gl_i32};
use crate::texture::{Filter, TextureFormat, Wrap};

/// Square RGBA8 layers with trilinear filtering that repeat on both axes.
#[derive(Debug)]
pub struct TextureArray {
    gl: Gl,
    raw: glow::Texture,
    bytes: usize,
    layers: u32,
}

impl Gl {
    /// Creates `layers` textures of `size`² tightly packed RGBA8 texels, one
    /// after the other in `data`, and builds their mip chains.
    pub fn create_texture_array(
        &self,
        size: u32,
        layers: u32,
        anisotropy: f32,
        data: &[u8],
    ) -> Result<TextureArray, GlError> {
        self.check_size(size, size)?;
        // 256 layers is the least that GL 3.3 and GLES 3.0 promise.
        if layers == 0 || layers > 256 {
            return Err(GlError::OutOfRange {
                what: "texture array layers",
                value: u64::from(layers),
            });
        }
        let expected = (size as usize).pow(2) * layers as usize * 4;
        if data.len() != expected {
            return Err(GlError::SizeMismatch {
                what: "texture array data",
                expected,
                actual: data.len(),
            });
        }
        let s = to_gl_i32("texture array size", size as usize)?;
        let n = to_gl_i32("texture array layers", layers as usize)?;
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "texture array",
            message,
        })?;
        let mut bytes = expected;
        let mut side = size as usize;
        while side > 1 {
            side /= 2;
            bytes += side * side * layers as usize * 4;
        }
        self.add_gpu_bytes(bytes);
        let texture = TextureArray {
            gl: self.clone(),
            raw,
            bytes,
            layers,
        };
        self.bind_texture_raw(0, glow::TEXTURE_2D_ARRAY, raw)?;
        let max = self.caps().max_anisotropy;
        // SAFETY: (current) (owned) `raw` is live and bound to unit 0 above.
        // (sized) `data` holds exactly size² * layers * 4 bytes (checked
        // above) and UNPACK_ALIGNMENT is 1. No pixel-unpack buffer is ever
        // bound. The anisotropy enum is only used where the driver has it.
        unsafe {
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_3d(
                glow::TEXTURE_2D_ARRAY,
                0,
                glow::RGBA8 as i32,
                s,
                s,
                n,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(data)),
            );
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::REPEAT),
                (glow::TEXTURE_WRAP_T, glow::REPEAT),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, name, value as i32);
            }
            if max > 1.0 && anisotropy > 1.0 {
                gl.tex_parameter_f32(
                    glow::TEXTURE_2D_ARRAY,
                    glow::TEXTURE_MAX_ANISOTROPY_EXT,
                    anisotropy.min(max),
                );
            }
            gl.generate_mipmap(glow::TEXTURE_2D_ARRAY);
        }
        Ok(texture)
    }
}

impl TextureArray {
    /// Binds the array to texture unit `unit`.
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl
            .bind_texture_raw(unit, glow::TEXTURE_2D_ARRAY, self.raw)
    }

    /// Number of layers.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// GPU bytes including the mip chains.
    pub fn size_bytes(&self) -> usize {
        self.bytes
    }
}

impl Drop for TextureArray {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.bytes);
        self.gl.forget_texture(self.raw);
        // SAFETY: (current) (owned) the texture is live and dropped exactly once.
        unsafe { self.gl.raw().delete_texture(self.raw) };
    }
}

/// What the layers of a [`TileArray`] hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileFormat {
    /// Texels as they are; [`TextureFormat::Rgba16f`] is not supported.
    Plain(TextureFormat),
    /// Blocks. The context must be able to sample them.
    Blocks(CompressedFormat),
}

impl TileFormat {
    /// Bytes of one square level.
    fn level_bytes(self, side: u32) -> usize {
        match self {
            Self::Plain(f) => (side as usize).pow(2) * f.bytes_per_texel(),
            Self::Blocks(f) => f.level_bytes(side, side),
        }
    }

    /// Bytes of a square tile with all its smaller levels.
    pub fn tile_bytes(self, side: u32) -> usize {
        sides(side).map(|s| self.level_bytes(s)).sum()
    }
}

/// Sides of the levels of a square texture, down to one texel.
fn sides(side: u32) -> impl Iterator<Item = u32> {
    (0..full_chain_len(side, side)).map(move |i| (side >> i).max(1))
}

/// Room for a number of square tiles of one size with all their smaller
/// levels, taken once. Filling a layer neither makes nor frees a texture and
/// never asks the driver for mipmaps, so it is safe in the middle of a flight.
#[derive(Debug)]
pub struct TileArray {
    gl: Gl,
    raw: glow::Texture,
    side: u32,
    layers: u32,
    format: TileFormat,
}

impl Gl {
    /// Takes room for `layers` tiles of `side`² texels. What they show is
    /// undefined until [`TileArray::fill`]. Trilinear, clamped to the edge.
    pub fn create_tile_array(
        &self,
        side: u32,
        layers: u32,
        format: TileFormat,
        anisotropy: f32,
    ) -> Result<TileArray, GlError> {
        self.check_size(side, side)?;
        if layers == 0 || layers > self.caps().max_array_layers {
            return Err(GlError::OutOfRange {
                what: "texture array layers",
                value: u64::from(layers),
            });
        }
        let n = to_gl_i32("texture array layers", layers as usize)?;
        let levels = full_chain_len(side, side);
        let (internal, layout, kind) = match format {
            TileFormat::Plain(f) => {
                let (internal, layout) = f.gl_formats();
                (internal as u32, layout, f.gl_type())
            }
            // The last two are only for the call that reads no texels.
            TileFormat::Blocks(f) => (f.gl_internal_format(), glow::RGBA, glow::UNSIGNED_BYTE),
        };
        // An error of someone else must not be taken for one of this texture.
        self.check_errors("before a tile array")?;
        let gl = self.raw();
        // SAFETY: (current) creating a texture name has no preconditions.
        let raw = unsafe { gl.create_texture() }.map_err(|message| GlError::Create {
            kind: "tile array",
            message,
        })?;
        let array = TileArray {
            gl: self.clone(),
            raw,
            side,
            layers,
            format,
        };
        self.add_gpu_bytes(array.size_bytes());
        self.bind_texture_raw(0, glow::TEXTURE_2D_ARRAY, raw)?;
        if self.caps().has_texture_storage() {
            let s = to_gl_i32("tile side", side as usize)?;
            let count = to_gl_i32("mip level count", levels)?;
            // SAFETY: (current) (owned) `raw` is live and bound to unit 0
            // above. The entry point exists where the check says so, and
            // reads no host memory.
            unsafe { gl.tex_storage_3d(glow::TEXTURE_2D_ARRAY, count, internal, s, s, n) };
        } else {
            for (i, s) in sides(side).enumerate() {
                let level = to_gl_i32("mip level", i)?;
                let s = to_gl_i32("tile side", s as usize)?;
                // SAFETY: (current) (owned) as above. `None` makes GL allocate
                // without reading host memory; desktop GL, the only one that
                // gets here, allows block formats in this call.
                unsafe {
                    gl.tex_image_3d(
                        glow::TEXTURE_2D_ARRAY,
                        level,
                        internal as i32,
                        s,
                        s,
                        n,
                        0,
                        layout,
                        kind,
                        glow::PixelUnpackData::Slice(None),
                    );
                }
            }
        }
        // SAFETY: (current) `raw` is bound to unit 0 on this target.
        unsafe {
            self.set_sampling(
                glow::TEXTURE_2D_ARRAY,
                Filter::Trilinear,
                Wrap::Clamp,
                anisotropy,
            );
        }
        // So much memory in one piece can be refused.
        self.check_errors("tile array")?;
        Ok(array)
    }
}

impl TileArray {
    /// Puts a tile into `layer`: every level, largest first.
    pub fn fill<L: AsRef<[u8]>>(&self, layer: u32, levels: &[L]) -> Result<(), GlError> {
        if layer >= self.layers {
            return Err(GlError::OutOfRange {
                what: "tile layer",
                value: u64::from(layer),
            });
        }
        let chain = full_chain_len(self.side, self.side);
        if levels.len() != chain {
            return Err(GlError::SizeMismatch {
                what: "tile level count",
                expected: chain,
                actual: levels.len(),
            });
        }
        for (side, level) in sides(self.side).zip(levels) {
            let (expected, actual) = (self.format.level_bytes(side), level.as_ref().len());
            if actual != expected {
                return Err(GlError::SizeMismatch {
                    what: "tile level data",
                    expected,
                    actual,
                });
            }
        }
        self.bind(0)?;
        let z = to_gl_i32("tile layer", layer as usize)?;
        let gl = self.gl.raw();
        // SAFETY: (current) plain state call; rows are tightly packed.
        unsafe { gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1) };
        for (i, (side, level)) in sides(self.side).zip(levels).enumerate() {
            let at = to_gl_i32("mip level", i)?;
            let s = to_gl_i32("tile side", side as usize)?;
            let target = glow::TEXTURE_2D_ARRAY;
            // SAFETY: (current) (owned) the array is live and bound to unit 0
            // above, `layer` and the level exist in it. (sized) `level` holds
            // exactly the bytes of a `side`² level in this format (checked
            // above). No pixel-unpack buffer is ever bound.
            unsafe {
                match self.format {
                    TileFormat::Plain(f) => gl.tex_sub_image_3d(
                        target,
                        at,
                        0,
                        0,
                        z,
                        s,
                        s,
                        1,
                        f.gl_formats().1,
                        f.gl_type(),
                        glow::PixelUnpackData::Slice(Some(level.as_ref())),
                    ),
                    TileFormat::Blocks(f) => gl.compressed_tex_sub_image_3d(
                        target,
                        at,
                        0,
                        0,
                        z,
                        s,
                        s,
                        1,
                        f.gl_internal_format(),
                        glow::CompressedPixelUnpackData::Slice(level.as_ref()),
                    ),
                }
            }
        }
        Ok(())
    }

    /// Binds the array to texture unit `unit`.
    pub fn bind(&self, unit: u32) -> Result<(), GlError> {
        self.gl
            .bind_texture_raw(unit, glow::TEXTURE_2D_ARRAY, self.raw)
    }

    /// Tiles it has room for.
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// GPU bytes of all layers.
    pub fn size_bytes(&self) -> usize {
        self.format.tile_bytes(self.side) * self.layers as usize
    }
}

impl Drop for TileArray {
    fn drop(&mut self) {
        self.gl.sub_gpu_bytes(self.size_bytes());
        self.gl.forget_texture(self.raw);
        // SAFETY: (current) (owned) the texture is live and dropped exactly once.
        unsafe { self.gl.raw().delete_texture(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_counts_all_its_levels() {
        assert_eq!(sides(8).collect::<Vec<_>>(), [8, 4, 2, 1]);
        let bc1 = TileFormat::Blocks(CompressedFormat::Bc1Srgb);
        // Levels under four texels still take a whole block.
        assert_eq!(bc1.tile_bytes(8), 32 + 8 + 8 + 8);
        assert_eq!(bc1.tile_bytes(512), 174_776);
        let rg8 = TileFormat::Plain(TextureFormat::Rg8);
        assert_eq!(rg8.tile_bytes(256), 174_762);
    }
}
