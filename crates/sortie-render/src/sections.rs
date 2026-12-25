//! Where the time of a frame goes: processor and graphics time of each part.
//!
//! Off unless the profiler panel or `--bench` asks for it; then a call costs
//! one test of a flag.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sortie_gl::{Gl, GpuLapTimer};

macro_rules! sections {
    ($($(#[$doc:meta])* $name:ident $label:literal,)*) => {
        /// A part of the frame, in the order in which they run.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Section { $($(#[$doc])* $name,)* }

        impl Section {
            /// Every section, in order.
            pub const ALL: &'static [Section] = &[$(Section::$name,)*];

            /// Short name for the panel and the benchmark.
            pub fn label(self) -> &'static str {
                match self { $(Section::$name => $label,)* }
            }
        }
    };
}

sections! {
    /// Window events, input and menus.
    Events "events",
    /// Flight, weapons and effects.
    Simulation "simulation",
    /// Building the scene, sound and music.
    Scene "scene",
    /// Reflected sky.
    SkyCube "sky-cube",
    /// Pictures on the cockpit's displays.
    Displays "displays",
    /// Sun shadows inside the cockpit and what the canopy reflects.
    CockpitLight "cockpit-light",
    /// Shadow maps of the jets.
    JetShadow "jet-shadow",
    /// Shadows and textures of the clouds.
    CloudPrepare "cloud-prepare",
    /// The ground.
    Terrain "terrain",
    /// Placing trees, bushes and building shadows.
    SceneryPrepare "scenery-build",
    /// Trees, buildings and clutter.
    Scenery "scenery",
    /// Ships, their wakes and their shadows on the sea.
    Ships "ships",
    /// Outsides of the jets.
    Jets "jets",
    /// People on the ground.
    People "people",
    /// Solid parts of the cockpit.
    Cockpit "cockpit",
    /// Sky, stars and lights of the ground.
    Sky "sky",
    /// Clouds and weather.
    Clouds "clouds",
    /// Plumes, lamps, smoke and fire.
    Effects "effects",
    /// Canopy and HUD glass.
    Glass "glass",
    /// Anti-aliasing, grade, blur and canopy bending.
    Post "post",
    /// HUD symbols, menus and this panel.
    Overlay "overlay",
    /// Waiting for the graphics chip (`--bench` only).
    Finish "finish",
    /// Handing the picture to the window.
    Swap "swap",
}

/// Number of sections.
pub const COUNT: usize = Section::ALL.len();

/// The times of one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSections {
    /// Number of the frame since measuring began.
    pub id: u64,
    /// Processor time by section.
    pub cpu: [Duration; COUNT],
    /// Graphics time by section, in the frames that measured it.
    pub gpu: Option<[Duration; COUNT]>,
}

impl FrameSections {
    /// Length of the whole frame.
    pub fn total(&self) -> Duration {
        self.cpu.iter().sum()
    }
}

/// Collects [`FrameSections`].
#[derive(Debug)]
pub struct SectionClock {
    gl: Gl,
    on: bool,
    id: u64,
    /// The section that runs, and since when.
    current: Option<(Section, Instant)>,
    cpu: [Duration; COUNT],
    gpu: Option<GpuLapTimer>,
    frames: VecDeque<FrameSections>,
    keep: usize,
}

impl SectionClock {
    /// A clock that is off and will remember `keep` frames.
    pub fn new(gl: &Gl, keep: usize) -> Self {
        Self {
            gl: gl.clone(),
            on: false,
            id: 0,
            current: None,
            cpu: [Duration::ZERO; COUNT],
            gpu: None,
            frames: VecDeque::new(),
            keep,
        }
    }

    /// Remembers every frame from now on.
    pub fn keep_all(&mut self) {
        self.keep = usize::MAX;
    }

    /// Whether this frame is measured.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Starts a frame, measured if `on`.
    pub fn start_frame(&mut self, on: bool) {
        if on && !self.on {
            self.frames.clear();
            // Mesa's software renderer returns nonsense for these.
            if self.gpu.is_none() && !self.gl.caps().software_renderer {
                self.gpu = self.gl.create_gpu_lap_timer();
            }
        }
        self.on = on;
        self.current = None;
        self.cpu = [Duration::ZERO; COUNT];
    }

    /// True in the frames whose GPU time is measured by section. The others
    /// measure it as a whole, which shows what the many queries cost. The
    /// choice is scrambled, or work that is done every second frame would
    /// always meet the same kind.
    pub fn splits_gpu(&self) -> bool {
        self.on && self.gpu.is_some() && self.id.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 63 == 1
    }

    /// Opens the GPU side of the frame if it is not open yet.
    pub fn begin_gpu(&mut self) {
        let id = self.id;
        if self.splits_gpu()
            && let Some(t) = &mut self.gpu
        {
            t.begin(id);
        }
    }

    /// Ends the section that runs and starts `section`.
    pub fn enter(&mut self, section: Section) {
        if !self.on {
            return;
        }
        self.close();
        if let Some(t) = &mut self.gpu {
            t.lap(section as u8);
        }
        self.current = Some((section, Instant::now()));
    }

    fn close(&mut self) {
        if let Some((s, since)) = self.current.take() {
            self.cpu[s as usize] += since.elapsed();
        }
    }

    /// Closes the GPU side of the frame.
    pub fn end_gpu(&mut self) {
        let Some(t) = self.gpu.as_mut().filter(|_| self.on) else {
            return;
        };
        t.end();
        let frames = &mut self.frames;
        t.collect(|id, laps| {
            // Frames are in order of their numbers.
            let Ok(i) = frames.binary_search_by_key(&id, |f| f.id) else {
                return;
            };
            let mut gpu = [Duration::ZERO; COUNT];
            for (tag, d) in laps {
                gpu[usize::from(*tag)] += *d;
            }
            frames[i].gpu = Some(gpu);
        });
    }

    /// Closes the frame.
    pub fn end_frame(&mut self) {
        if !self.on {
            return;
        }
        self.close();
        if self.frames.len() >= self.keep {
            self.frames.pop_front();
        }
        self.frames.push_back(FrameSections {
            id: self.id,
            cpu: self.cpu,
            gpu: None,
        });
        self.id += 1;
    }

    /// The remembered frames, oldest first.
    pub fn frames(&self) -> impl ExactSizeIterator<Item = &FrameSections> {
        self.frames.iter()
    }

    /// Mean processor and graphics time of `section`.
    pub fn mean(&self, section: Section) -> (Duration, Option<Duration>) {
        let i = section as usize;
        let mean = |sum: Duration, n: usize| sum / u32::try_from(n.max(1)).unwrap_or(u32::MAX);
        let cpu = self.frames.iter().map(|f| f.cpu[i]).sum();
        let gpu = self.frames.iter().filter_map(|f| f.gpu.map(|g| g[i]));
        let (sum, n) = gpu.fold((Duration::ZERO, 0), |(s, n), d| (s + d, n + 1));
        (mean(cpu, self.frames.len()), (n > 0).then(|| mean(sum, n)))
    }
}
