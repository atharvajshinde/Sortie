//! Shader dialect handling and GPU programs.
//!
//! Shader sources are written once in a dialect-neutral subset of GLSL ES
//! 3.00 and **must not** contain a `#version` line. At load time
//! [`ShaderDialect::assemble`] prepends either `#version 300 es` (GLES) or
//! `#version 140` (desktop GL 3.1) plus a small prelude:
//!
//! * `SORTIE_GLES` is defined to `1` on GLES and `0` on desktop GL.
//! * Default precisions are declared (`highp` float and int; on GLES also
//!   `mediump` samplers). GLSL 1.40 accepts and ignores precision qualifiers.
//!
//! Portability rules for shader authors, enforced by review and by running
//! every shader on both dialects in tests:
//!
//! * No `layout(location = N)` qualifiers: attribute locations are bound by
//!   name through [`ProgramDesc::attributes`], and the single fragment output
//!   through [`ProgramDesc::fragment_output`].
//! * Use `in`/`out`, `texture()`, and `gl_VertexID`, which both dialects have.

use glow::HasContext;

use crate::context::Gl;
use crate::error::GlError;
use crate::{Api, Capabilities};

/// Shader stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Vertex shader.
    Vertex,
    /// Fragment shader.
    Fragment,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
        }
    }

    fn gl_enum(self) -> u32 {
        match self {
            Self::Vertex => glow::VERTEX_SHADER,
            Self::Fragment => glow::FRAGMENT_SHADER,
        }
    }
}

/// The concrete GLSL dialect used for the running context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderDialect {
    /// `#version 140` for desktop OpenGL 3.1 and newer.
    Glsl140,
    /// `#version 300 es` for OpenGL ES 3.0 and newer.
    Essl300,
}

impl ShaderDialect {
    /// Dialect for a context.
    pub fn for_caps(caps: &Capabilities) -> Self {
        match caps.api {
            Api::Desktop => Self::Glsl140,
            Api::Es => Self::Essl300,
        }
    }

    /// The header prepended to every shader of `stage`.
    pub fn header(self, stage: Stage) -> &'static str {
        match (self, stage) {
            (Self::Glsl140, _) => {
                "#version 140\n#define SORTIE_GLES 0\nprecision highp float;\nprecision highp int;\n"
            }
            (Self::Essl300, Stage::Vertex) => {
                "#version 300 es\n#define SORTIE_GLES 1\nprecision highp float;\nprecision highp int;\n"
            }
            (Self::Essl300, Stage::Fragment) => {
                "#version 300 es\n#define SORTIE_GLES 1\nprecision highp float;\nprecision highp int;\nprecision mediump sampler2D;\nprecision mediump samplerCube;\n"
            }
        }
    }

    /// Builds the final source for one stage.
    ///
    /// Fails if `body` contains its own `#version` directive, which would
    /// defeat the single-source policy.
    pub fn assemble(self, label: &str, stage: Stage, body: &str) -> Result<String, GlError> {
        if body
            .lines()
            .any(|line| line.trim_start().starts_with("#version"))
        {
            return Err(GlError::ShaderCompile {
                label: label.to_owned(),
                stage: stage.name(),
                log: "shader sources must not contain #version; the dialect header adds it"
                    .to_owned(),
            });
        }
        let header = self.header(stage);
        let mut out = String::with_capacity(header.len() + body.len() + 16);
        out.push_str(header);
        out.push_str("#line 1\n");
        out.push_str(body);
        Ok(out)
    }
}

/// Everything needed to build a [`Program`].
#[derive(Debug, Clone, Copy)]
pub struct ProgramDesc<'a> {
    /// Name used in logs and error messages.
    pub label: &'a str,
    /// Dialect-neutral vertex shader body.
    pub vertex: &'a str,
    /// Dialect-neutral fragment shader body.
    pub fragment: &'a str,
    /// Vertex attribute locations, bound by name before linking.
    pub attributes: &'a [(u32, &'a str)],
    /// Name of the single `out vec4` of the fragment shader.
    pub fragment_output: &'a str,
}

/// A linked GPU program.
#[derive(Debug)]
pub struct Program {
    gl: Gl,
    raw: glow::Program,
    label: String,
}

/// A uniform location within a specific [`Program`].
///
/// A uniform the driver optimised away is represented by a `None` location;
/// setting it is a harmless no-op, as in GL itself.
#[derive(Debug, Clone)]
pub struct Uniform {
    program: glow::Program,
    location: Option<glow::UniformLocation>,
}

impl Gl {
    /// Compiles and links a program from dialect-neutral sources.
    pub fn create_program(&self, desc: &ProgramDesc<'_>) -> Result<Program, GlError> {
        let dialect = ShaderDialect::for_caps(self.caps());
        let vs = self.compile_stage(desc.label, Stage::Vertex, dialect, desc.vertex)?;
        let fs = match self.compile_stage(desc.label, Stage::Fragment, dialect, desc.fragment) {
            Ok(fs) => fs,
            Err(e) => {
                // SAFETY: (current) (owned) `vs` was created above and is unused.
                unsafe { self.raw().delete_shader(vs) };
                return Err(e);
            }
        };
        let gl = self.raw();
        // SAFETY: (current) (owned) `vs`/`fs` are live shaders created above;
        // `program` is created here; attribute indices are plain integers that
        // GL validates (an out-of-range index fails the link, not memory).
        let linked = unsafe {
            let program = gl.create_program().map_err(|message| GlError::Create {
                kind: "program",
                message,
            });
            match program {
                Ok(program) => {
                    gl.attach_shader(program, vs);
                    gl.attach_shader(program, fs);
                    for (index, name) in desc.attributes {
                        gl.bind_attrib_location(program, *index, name);
                    }
                    if self.caps().api == Api::Desktop {
                        gl.bind_frag_data_location(program, 0, desc.fragment_output);
                    }
                    gl.link_program(program);
                    gl.detach_shader(program, vs);
                    gl.detach_shader(program, fs);
                    let ok = gl.get_program_link_status(program);
                    let log = gl.get_program_info_log(program);
                    if ok {
                        Ok((program, log))
                    } else {
                        gl.delete_program(program);
                        Err(GlError::ProgramLink {
                            label: desc.label.to_owned(),
                            log,
                        })
                    }
                }
                Err(e) => Err(e),
            }
        };
        // SAFETY: (current) (owned) both shaders are live and now detached.
        unsafe {
            gl.delete_shader(vs);
            gl.delete_shader(fs);
        }
        let (raw, log) = linked?;
        if !log.trim().is_empty() {
            tracing::debug!(target: "sortie_gl", "program `{}` link log: {}", desc.label, log.trim());
        }
        Ok(Program {
            gl: self.clone(),
            raw,
            label: desc.label.to_owned(),
        })
    }

    fn compile_stage(
        &self,
        label: &str,
        stage: Stage,
        dialect: ShaderDialect,
        body: &str,
    ) -> Result<glow::Shader, GlError> {
        let source = dialect.assemble(label, stage, body)?;
        let gl = self.raw();
        // SAFETY: (current) the shader object is created, used and (on
        // failure) deleted entirely within this block.
        unsafe {
            let shader = gl
                .create_shader(stage.gl_enum())
                .map_err(|message| GlError::Create {
                    kind: "shader",
                    message,
                })?;
            gl.shader_source(shader, &source);
            gl.compile_shader(shader);
            if gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                if !log.trim().is_empty() {
                    tracing::debug!(target: "sortie_gl", "shader `{label}` ({}) log: {}", stage.name(), log.trim());
                }
                Ok(shader)
            } else {
                let log = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                Err(GlError::ShaderCompile {
                    label: label.to_owned(),
                    stage: stage.name(),
                    log,
                })
            }
        }
    }
}

impl Program {
    /// Label given at creation.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Looks up a uniform by name. Do this once at load time, not per frame.
    pub fn uniform(&self, name: &str) -> Uniform {
        // SAFETY: (current) (owned) `self.raw` is a live, linked program.
        let location = unsafe { self.gl.raw().get_uniform_location(self.raw, name) };
        if location.is_none() {
            tracing::debug!(target: "sortie_gl", "program `{}`: uniform `{name}` not active", self.label);
        }
        Uniform {
            program: self.raw,
            location,
        }
    }

    /// Binds the program for drawing (skipped if already bound).
    pub fn bind(&self) {
        self.gl.bind_program_raw(Some(self.raw));
    }

    fn location<'u>(&self, uniform: &'u Uniform) -> Option<&'u glow::UniformLocation> {
        if uniform.program != self.raw {
            tracing::error!(target: "sortie_gl", "uniform from another program set on `{}`; ignored", self.label);
            return None;
        }
        self.bind();
        uniform.location.as_ref()
    }

    /// Sets a `float` uniform.
    pub fn set_f32(&self, uniform: &Uniform, v: f32) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`.
        unsafe { self.gl.raw().uniform_1_f32(loc, v) };
    }

    /// Sets a `vec2` uniform.
    pub fn set_vec2(&self, uniform: &Uniform, v: [f32; 2]) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`.
        unsafe { self.gl.raw().uniform_2_f32(loc, v[0], v[1]) };
    }

    /// Sets a `vec3` uniform.
    pub fn set_vec3(&self, uniform: &Uniform, v: [f32; 3]) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`.
        unsafe { self.gl.raw().uniform_3_f32(loc, v[0], v[1], v[2]) };
    }

    /// Sets a `vec4` uniform.
    pub fn set_vec4(&self, uniform: &Uniform, v: [f32; 4]) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`.
        unsafe { self.gl.raw().uniform_4_f32(loc, v[0], v[1], v[2], v[3]) };
    }

    /// Sets the first `v.len()` elements of a `vec4` array uniform.
    pub fn set_vec4_array(&self, uniform: &Uniform, v: &[[f32; 4]]) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`;
        // GL ignores elements past the end of the declared array.
        unsafe { self.gl.raw().uniform_4_f32_slice(loc, v.as_flattened()) };
    }

    /// Sets a `mat3` uniform from 9 column-major floats.
    pub fn set_mat3(&self, uniform: &Uniform, m: &[f32; 9]) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`;
        // the slice holds exactly one mat3.
        unsafe { self.gl.raw().uniform_matrix_3_f32_slice(loc, false, m) };
    }

    /// Sets a `mat4` uniform from 16 column-major floats.
    pub fn set_mat4(&self, uniform: &Uniform, m: &[f32; 16]) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`;
        // the slice holds exactly one mat4.
        unsafe { self.gl.raw().uniform_matrix_4_f32_slice(loc, false, m) };
    }

    /// Sets an `int` or sampler uniform.
    pub fn set_i32(&self, uniform: &Uniform, v: i32) {
        let loc = self.location(uniform);
        // SAFETY: (current) the program owning `loc` is bound by `location`.
        unsafe { self.gl.raw().uniform_1_i32(loc, v) };
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        crate::state::forget(&self.gl.inner.cache.program, self.raw);
        // SAFETY: (current) (owned) the program is live and dropped exactly once.
        unsafe { self.gl.raw().delete_program(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_start_with_the_right_version() {
        for stage in [Stage::Vertex, Stage::Fragment] {
            assert!(
                ShaderDialect::Glsl140
                    .header(stage)
                    .starts_with("#version 140\n")
            );
            assert!(
                ShaderDialect::Essl300
                    .header(stage)
                    .starts_with("#version 300 es\n")
            );
        }
        assert!(
            ShaderDialect::Essl300
                .header(Stage::Fragment)
                .contains("precision mediump sampler2D;")
        );
        assert!(
            !ShaderDialect::Glsl140
                .header(Stage::Fragment)
                .contains("sampler2D")
        );
    }

    #[test]
    fn assemble_prepends_header_and_line_directive() {
        let src = ShaderDialect::Essl300
            .assemble("t", Stage::Vertex, "void main() {}\n")
            .expect("valid source");
        assert!(src.starts_with("#version 300 es\n#define SORTIE_GLES 1\n"));
        assert!(src.ends_with("#line 1\nvoid main() {}\n"));
    }

    #[test]
    fn assemble_rejects_embedded_version() {
        let err = ShaderDialect::Glsl140
            .assemble(
                "t",
                Stage::Fragment,
                "  #version 330 core\nvoid main() {}\n",
            )
            .expect_err("must reject #version");
        assert!(matches!(err, GlError::ShaderCompile { .. }));
    }
}
