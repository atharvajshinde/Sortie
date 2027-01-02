//! Optional OptiX worker. Keep the CUDA context and terrain resident across sun updates.
use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use glam::Vec3;
use sortie_terrain::Heightfield;

use crate::cloud_volume::bake_sun_map;
use crate::sun_map::Bake;

struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

impl Worker {
    fn start(hf: &Heightfield) -> io::Result<Self> {
        let path = std::env::current_exe()?.with_file_name("sortie-rtx");
        let mut worker = Self(
            Command::new(path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let input = worker.0.stdin.as_mut().expect("piped stdin");
        input.write_all(&hf.size().to_le_bytes())?;
        input.write_all(&(hf.spacing_m() as f32).to_le_bytes())?;
        let heights: Vec<u8> = hf
            .samples()
            .iter()
            .flat_map(|&q| (hf.dequantise(q) as f32).to_le_bytes())
            .collect();
        input.write_all(&heights)?;
        Ok(worker)
    }

    fn trace(&mut self, sun: Vec3, count: usize) -> io::Result<Vec<u8>> {
        let input = self.0.stdin.as_mut().expect("piped stdin");
        for component in [sun.x, sun.y.max(0.004), sun.z] {
            input.write_all(&component.to_le_bytes())?;
        }
        let mut light = vec![0; count];
        self.0
            .stdout
            .as_mut()
            .expect("piped stdout")
            .read_exact(&mut light)?;
        Ok(light)
    }
}

pub fn mountain_shadows(hf: Heightfield) -> Bake {
    let worker = Mutex::new(
        (std::env::var("SORTIE_RTX").as_deref() == Ok("1"))
            .then(|| {
                Worker::start(&hf)
                    .map_err(|e| tracing::warn!("RTX unavailable, using CPU shadows: {e}"))
                    .ok()
            })
            .flatten(),
    );
    Arc::new(move |sun, _| {
        let mut worker = worker.lock().expect("shadow worker");
        if let Some(active) = worker.as_mut() {
            match active.trace(sun, hf.samples().len()) {
                Ok(light) => {
                    tracing::info!("OptiX traced mountain shadows ({} rays)", light.len() * 4);
                    return light;
                }
                Err(e) => {
                    tracing::warn!("RTX failed, using CPU shadows: {e}");
                    *worker = None;
                }
            }
        }
        bake_sun_map(&hf, sun)
    })
}
