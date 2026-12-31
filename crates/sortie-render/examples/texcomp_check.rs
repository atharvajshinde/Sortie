//! Checks the texture encoders against the real GPU decoder: uploads the
//! terrain macro colour as plain sRGB RGBA8 and in every compressed format
//! the context offers, reads every texel of level 0 back with `texelFetch`,
//! and prints the error in sRGB code values.
//!
//! ```text
//! SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1 \
//!   cargo run --release -p sortie-render --example texcomp_check -- [desktop|es] [terrain dir]
//! ```

use std::error::Error;
use std::io::Write;
use std::time::Instant;

use sortie_gl::{
    ApiRequest, BlendMode, CompressedFormat, CompressedTextureDesc, DepthMode, Filter, GlWindow,
    ProgramDesc, TextureDesc, TextureFormat, Viewport, WindowConfig, Wrap,
};
use sortie_render::texcomp::compress_srgba_mips;
use sortie_terrain::Terrain;

const SIZE: u32 = 1024;

const FRAG: &str = "
uniform sampler2D u_tex;
out vec4 frag_color;
vec3 encode(vec3 l) {
    return mix(l * 12.92, 1.055 * pow(l, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, l));
}
void main() {
    vec4 t = texelFetch(u_tex, ivec2(gl_FragCoord.xy), 0);
    frag_color = vec4(encode(t.rgb), t.a);
}
";

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let api = match args.next().as_deref() {
        Some("es") => ApiRequest::Es,
        _ => ApiRequest::Desktop,
    };
    let dir = args
        .next()
        .unwrap_or_else(|| "data/terrain/sierra".to_owned());
    let terrain = Terrain::load(std::path::Path::new(&dir))?;
    let macro_color = sortie_terrain::bake::load_or_bake_macro_color(&terrain)?;
    // A SIZE x SIZE crop of level 0 keeps the readback small.
    let (sw, sh) = (macro_color.width, macro_color.height);
    let mut src = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let t = macro_color.texels
                [((y + sh / 3).min(sh - 1) * sw + (x + sw / 3).min(sw - 1)) as usize];
            src.extend_from_slice(&t);
        }
    }

    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let window = GlWindow::create(
        &video,
        &WindowConfig {
            title: "texcomp_check".to_owned(),
            width: 64,
            height: 64,
            fullscreen: false,
            vsync: false,
            api,
            hidden: true,
        },
    )?;
    let gl = window.gl().clone();
    let mut out = std::io::stdout().lock();
    writeln!(out, "context: {}", window.context_label())?;
    let program = gl.create_program(&ProgramDesc {
        label: "texcomp_check",
        vertex: include_str!("../../../data/shaders/fullscreen.vert"),
        fragment: FRAG,
        attributes: &[],
        fragment_output: "frag_color",
    })?;
    let u_tex = program.uniform("u_tex");
    let vao = gl.create_empty_vertex_array()?;
    let target = gl.create_render_target(SIZE, SIZE)?;

    let read = |tex: &sortie_gl::Texture2d| -> Result<Vec<u8>, Box<dyn Error>> {
        gl.bind_render_target(Some(&target));
        gl.set_viewport(Viewport::full(SIZE, SIZE))?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        program.bind();
        tex.bind(0)?;
        program.set_i32(&u_tex, 0);
        gl.draw_triangles(&vao, 0, 3)?;
        let image = gl.read_pixels_rgba(SIZE, SIZE)?;
        gl.check_errors("texcomp_check readback")?;
        // Readback is top row first; flip to upload order.
        let row = SIZE as usize * 4;
        let mut out = Vec::with_capacity(image.pixels.len());
        for r in image.pixels.chunks(row).rev() {
            out.extend_from_slice(r);
        }
        Ok(out)
    };

    let plain = gl.create_texture_2d(&TextureDesc {
        width: SIZE,
        height: SIZE,
        format: TextureFormat::Srgba8,
        filter: Filter::Trilinear,
        wrap: Wrap::Clamp,
        anisotropy: 1.0,
        data: Some(&src),
    })?;
    let reference = read(&plain)?;

    let formats: Vec<CompressedFormat> = [
        CompressedFormat::Bc3Srgb,
        CompressedFormat::Etc2Srgba8,
        CompressedFormat::Bc1Srgb,
    ]
    .into_iter()
    .filter(|f| match f {
        CompressedFormat::Bc3Srgb => gl.caps().srgba_block_format() == Some(*f),
        CompressedFormat::Bc1Srgb => gl.caps().has_bc1_srgb(),
        CompressedFormat::Etc2Srgba8 => {
            gl.caps().srgba_block_format() == Some(*f)
                || gl.caps().extensions.contains("GL_ARB_ES3_compatibility")
        }
    })
    .collect();
    for format in formats {
        let t0 = Instant::now();
        let levels = compress_srgba_mips(&src, SIZE, SIZE, format);
        let encode_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let tex = gl.create_compressed_texture_2d(&CompressedTextureDesc {
            width: SIZE,
            height: SIZE,
            format,
            levels: &levels,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
        })?;
        let got = read(&tex)?;
        let (mut se, mut worst_rgb, mut worst_a) = (0f64, 0i32, 0i32);
        for (p, q) in reference.chunks(4).zip(got.chunks(4)) {
            for c in 0..3 {
                let d = i32::from(p[c]) - i32::from(q[c]);
                se += f64::from(d * d);
                worst_rgb = worst_rgb.max(d.abs());
            }
            worst_a = worst_a.max((i32::from(p[3]) - i32::from(q[3])).abs());
        }
        let rms = (se / (f64::from(SIZE * SIZE) * 3.0)).sqrt();
        let psnr = 20.0 * (255.0 / rms).log10();
        writeln!(
            out,
            "{format:?}: encode {encode_ms:.0} ms for {SIZE}² with mips, {:.2} MB vs {:.2} MB; \
             rgb rms {rms:.2} (PSNR {psnr:.1} dB), worst rgb {worst_rgb}, worst alpha {worst_a}",
            tex.size_bytes() as f64 / 1048576.0,
            plain.size_bytes() as f64 / 1048576.0,
        )?;
    }
    Ok(())
}
