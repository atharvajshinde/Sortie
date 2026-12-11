//! `sortie-tools terrain`: generate the Vale and preview it.

use std::time::Instant;

use sortie_gl::RgbaImage;
use sortie_render::capture;
use sortie_terrain::Terrain;
use sortie_terrain::bake;
use sortie_terrain::generate::{ValeParams, generate_vale};

use crate::args::TerrainArgs;
use crate::harness::HarnessError;

/// Generates, writes, reloads (proving the files are valid) and optionally
/// previews the terrain.
pub fn run(a: &TerrainArgs) -> Result<(), HarnessError> {
    let params = if a.test_map {
        ValeParams::test_map()
    } else {
        ValeParams::vale()
    };
    let t0 = Instant::now();
    let generated = generate_vale(&params)?;
    tracing::info!("generated in {:.1} s", t0.elapsed().as_secs_f64());
    generated.write(&a.out_dir)?;
    let terrain = Terrain::load(&a.out_dir)?;
    let (lo, hi) = terrain.heightfield.sample_range_m();
    tracing::info!(
        "{}: {} samples at {} m ({:.2} km square), heights {lo:.1}..{hi:.1} m, land use {}x{}",
        a.out_dir.display(),
        terrain.heightfield.size(),
        terrain.heightfield.spacing_m(),
        terrain.heightfield.extent_m() / 1000.0,
        terrain.land_use.size(),
        terrain.land_use.size(),
    );
    for (class, frac) in sortie_terrain::LandUse::ALL
        .iter()
        .zip(terrain.land_use.class_fractions())
    {
        tracing::info!("  {class:?}: {:.2} %", frac * 100.0);
    }
    if let Some(path) = &a.preview {
        let image = preview(&terrain);
        capture::write_png(path, &image)?;
        tracing::info!("preview -> {}", path.display());
    }
    Ok(())
}

/// Macro colour lit by a late-morning sun from the south-east, with the
/// baked ambient occlusion: a quick top-down look at the whole map.
fn preview(t: &Terrain) -> RgbaImage {
    let started = Instant::now();
    let color = bake::macro_color(t);
    let surface = bake::surface(t);
    tracing::info!("bakes in {:.1} s", started.elapsed().as_secs_f64());
    let (w, h) = (color.width as usize, color.height as usize);
    let sw = surface.width as usize;
    // Sun from the south-south-east, 40 degrees up (Z points south).
    let sun = glam::Vec3::new(0.35, 0.64, 0.68).normalize();
    let mut pixels = Vec::with_capacity(w * h * 4);
    for j in 0..h {
        for i in 0..w {
            let c = color.texels[j * w + i];
            let si = (i * (sw - 1)) / w.max(1);
            let sj = (j * (sw - 1)) / h.max(1);
            let s = surface.texels[sj * sw + si];
            let nx = f32::from(s[0]) / 127.5 - 1.0;
            let nz = f32::from(s[1]) / 127.5 - 1.0;
            let n = glam::Vec3::new(nx, (1.0 - nx * nx - nz * nz).max(0.0).sqrt(), nz);
            let ao = f32::from(s[2]) / 255.0;
            let light = 0.9 * n.dot(sun).max(0.0) + 0.35 * ao;
            for &ch in &c[..3] {
                let lin = bake::srgb_to_linear(f32::from(ch) / 255.0) * light;
                pixels.push((bake::linear_to_srgb(lin) * 255.0).round() as u8);
            }
            pixels.push(255);
        }
    }
    RgbaImage {
        width: w as u32,
        height: h as u32,
        pixels,
    }
}
