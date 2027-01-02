//! Optional NVIDIA Super Resolution. The native bridge owns all shared images.
use crate::Gl;

#[cfg(sortie_dlss)]
unsafe extern "C" {
    fn sortie_dlss_create(w: u32, h: u32, width: u32, height: u32) -> *mut std::ffi::c_void;
    fn sortie_dlss_eval(handle: *mut std::ffi::c_void, x: f32, y: f32, reset: bool) -> bool;
    fn sortie_dlss_destroy(handle: *mut std::ffi::c_void);
}

#[derive(Debug)]
pub struct Dlss {
    #[cfg(sortie_dlss)]
    handle: std::ptr::NonNull<std::ffi::c_void>,
    _gl: Gl,
}

impl Dlss {
    pub fn new(gl: &Gl, [w, h]: [u32; 2], [width, height]: [u32; 2]) -> Option<Self> {
        #[cfg(sortie_dlss)]
        if gl.caps().api == crate::Api::Desktop
            && [
                "GL_EXT_memory_object_fd",
                "GL_EXT_semaphore_fd",
                "GL_ARB_direct_state_access",
            ]
            .iter()
            .all(|ext| gl.caps().extensions.contains(*ext))
        {
            // SAFETY: (current) dimensions passed by value, null on initialization failure.
            let ptr = unsafe { sortie_dlss_create(w, h, width, height) };
            return std::ptr::NonNull::new(ptr).map(|handle| Self {
                handle,
                _gl: gl.clone(),
            });
        }
        let _ = (gl, w, h, width, height);
        None
    }

    /// Run the bound full-screen input pass and reconstruct into the bound output.
    pub fn evaluate(&mut self, jitter: [f32; 2], reset: bool) -> bool {
        #[cfg(sortie_dlss)]
        // SAFETY: (current, owned) the live handle and its GL images belong to this thread.
        unsafe {
            sortie_dlss_eval(self.handle.as_ptr(), jitter[0], jitter[1], reset)
        }
        #[cfg(not(sortie_dlss))]
        {
            let _ = (jitter, reset);
            false
        }
    }
}

#[cfg(sortie_dlss)]
impl Drop for Dlss {
    fn drop(&mut self) {
        // SAFETY: (current, owned) only Drop frees the unique handle returned by create.
        unsafe { sortie_dlss_destroy(self.handle.as_ptr()) }
    }
}
