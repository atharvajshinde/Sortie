//! Pictures on menu cards, from `data/pictures/`. Each is read on a thread of
//! its own when a page first shows it, and given back some time after the last.

use std::collections::HashMap;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use sortie_gl::{
    AttribKind, Buffer, BufferKind, BufferUsage, Filter, Gl, GlError, Program, ProgramDesc,
    Texture2d, TextureDesc, TextureFormat, Uniform, VertexArray, VertexAttribute, Wrap,
};

use crate::shaders;
use crate::ui::Rect;
use crate::worker::{Job, Progress};

/// position (2 x f32) + uv (2 x f32).
const STRIDE: usize = 16;
/// The overlay is drawn up to three times a frame, mostly without pictures;
/// after this many draws without one the page is gone.
const IDLE_DRAWS: u32 = 600;
/// Larger files are not pictures for a card.
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// A picture to draw.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    /// File name in the folder, without its ending.
    pub(crate) name: String,
    /// On the screen, pixels.
    pub(crate) rect: Rect,
    /// The part of it that shows: left, top, right and bottom, as shares.
    pub(crate) part: [f32; 4],
    pub(crate) opacity: f32,
}

#[derive(Debug)]
struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(Debug)]
enum Slot {
    Reading(Job<Option<Image>>),
    Ready(Texture2d),
    /// The file is missing or damaged; the log has said so.
    Without,
}

#[derive(Debug)]
pub(crate) struct Pictures {
    program: Program,
    u_viewport_px: Uniform,
    u_picture: Uniform,
    u_opacity: Uniform,
    vertices: Buffer,
    vao: VertexArray,
    dir: Option<PathBuf>,
    slots: HashMap<String, Slot>,
    idle_draws: u32,
    /// Wait for files instead of leaving their place empty.
    pub(crate) patient: bool,
}

impl Pictures {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "picture",
            vertex: shaders::PICTURE_VERT,
            fragment: shaders::PICTURE_FRAG,
            attributes: &[(0, "a_position"), (1, "a_uv")],
            fragment_output: "frag_color",
        })?;
        let vertices = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let pair = |location, offset| VertexAttribute {
            location,
            components: 2,
            kind: AttribKind::F32,
            offset,
        };
        let vao = gl.create_vertex_array(&vertices, None, STRIDE, &[pair(0, 0), pair(1, 8)])?;
        Ok(Self {
            u_viewport_px: program.uniform("u_viewport_px"),
            u_picture: program.uniform("u_picture"),
            u_opacity: program.uniform("u_opacity"),
            program,
            vertices,
            vao,
            dir: sortie_core::paths::find_data_dir().map(|d| d.join("pictures")),
            slots: HashMap::new(),
            idle_draws: 0,
            patient: false,
        })
    }

    /// Notes a draw without pictures; after many of them all are freed.
    pub(crate) fn rest(&mut self) {
        if self.slots.is_empty() {
            return;
        }
        self.idle_draws += 1;
        if self.idle_draws > IDLE_DRAWS {
            self.slots.clear();
        }
    }

    /// Draws `p`, unless its file is still being read or cannot be used.
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        viewport_px: [f32; 2],
        p: &Placed,
    ) -> Result<(), GlError> {
        self.idle_draws = 0;
        let r = p.rect;
        if r.w <= 0.0 || r.h <= 0.0 || !self.fetch(gl, &p.name)? {
            return Ok(());
        }
        let Some(Slot::Ready(texture)) = self.slots.get(&p.name) else {
            return Ok(());
        };
        let (x1, y1) = (r.right(), r.bottom());
        let [u0, v0, u1, v1] = p.part;
        let corners = [
            [r.x, r.y, u0, v0],
            [x1, r.y, u1, v0],
            [x1, y1, u1, v1],
            [r.x, r.y, u0, v0],
            [x1, y1, u1, v1],
            [r.x, y1, u0, v1],
        ];
        let bytes: Vec<u8> = corners
            .iter()
            .flatten()
            .flat_map(|f: &f32| f.to_ne_bytes())
            .collect();
        self.vertices.upload(&bytes)?;
        texture.bind(0)?;
        self.program.set_i32(&self.u_picture, 0);
        self.program.set_f32(&self.u_opacity, p.opacity);
        self.program.set_vec2(&self.u_viewport_px, viewport_px);
        self.program.bind();
        gl.draw_triangles(&self.vao, 0, corners.len())
    }

    /// Whether the picture is on the GPU; starts reading it if it is new.
    fn fetch(&mut self, gl: &Gl, name: &str) -> Result<bool, GlError> {
        if !self.slots.contains_key(name) {
            let file = self.dir.as_ref().map(|d| d.join(format!("{name}.png")));
            let job = Job::start(move || {
                let file = file?;
                read(&file)
                    .inspect_err(|e| tracing::warn!("{}: {e}", file.display()))
                    .ok()
            });
            self.slots.insert(name.to_owned(), Slot::Reading(job));
        }
        let read = match self.slots.get(name) {
            Some(Slot::Reading(job)) => job.poll(self.patient),
            Some(Slot::Ready(_)) => return Ok(true),
            _ => return Ok(false),
        };
        let slot = match read {
            Progress::Running => return Ok(false),
            Progress::Done(Some(image)) => Slot::Ready(gl.create_texture_2d(&TextureDesc {
                width: image.width,
                height: image.height,
                format: TextureFormat::Rgba8,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: 1.0,
                data: Some(&image.rgba),
            })?),
            Progress::Done(None) | Progress::Failed => Slot::Without,
        };
        let ready = matches!(slot, Slot::Ready(_));
        self.slots.insert(name.to_owned(), slot);
        Ok(ready)
    }
}

/// Reads an 8-bit colour PNG.
fn read(path: &Path) -> Result<Image, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let size = reader.output_buffer_size().ok_or("too large")?;
    if size > MAX_BYTES {
        return Err("too large".to_owned());
    }
    let mut bytes = vec![0u8; size];
    let info = reader.next_frame(&mut bytes).map_err(|e| e.to_string())?;
    bytes.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes,
        png::ColorType::Rgb => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        other => return Err(format!("{other:?} pictures are not read")),
    };
    Ok(Image {
        width: info.width,
        height: info.height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_damaged_file_is_an_error_and_no_panic() {
        assert!(read(Path::new("no/such.png")).is_err());
        assert!(read(Path::new(file!())).is_err());
    }
}
