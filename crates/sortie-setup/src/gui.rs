//! The setup window: installs, updates or removes Sortie.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::{Keycode, Mod};
use sdl2::mouse::{MouseButton, SystemCursor};
use sdl2::pixels::PixelFormatEnum;
use sortie_update::{
    DEFAULT_SPARE_BYTES, Manifest, StageProgress, apply_swap, confirm_launch, current_platform,
    fetch_manifest, files_url, manifest_url, prepare_swap, stage_update,
};

use crate::platform::{
    self, default_install_dir, folder_for_game, launch_game, refuse_folder, register_install,
    typed_folder, uninstall_files,
};
use crate::render::{FolderNote, HEIGHT, Painter, Phase, Screen, Target, View, WIDTH, size_text};

/// The folder is looked at once it has not changed for this long.
const LOOK_AFTER: Duration = Duration::from_millis(200);
/// The download speed is the average over this time.
const SPEED_OVER: Duration = Duration::from_secs(4);
/// The processor draws the window, so 30 pictures a second must do.
const FRAME: Duration = Duration::from_millis(33);

/// Size of an install, from the newest release.
#[derive(Debug, Clone)]
struct Latest {
    version: String,
    download_bytes: u64,
    installed_bytes: u64,
}

/// What a folder looks like on the disk.
#[derive(Debug)]
struct Look {
    folder: PathBuf,
    installed: Option<String>,
    other_files: bool,
    free: Option<u64>,
}

/// Answers of the threads that keep slow work out of the window.
enum Answer {
    Latest(Latest),
    Looked(Look),
    Picked(Result<Option<PathBuf>, String>),
    Installed(Result<String, String>),
}

/// An install that is under way.
struct Job {
    progress: StageProgress,
    phase: Arc<AtomicU8>,
    speed: Speed,
}

impl Job {
    fn phase(&self) -> Phase {
        Phase::ALL[usize::from(self.phase.load(Ordering::Relaxed)).min(Phase::ALL.len() - 1)]
    }
}

/// Average speed of a growing number of bytes.
#[derive(Debug, Default)]
struct Speed {
    samples: Vec<(Instant, u64)>,
    /// Bytes have come in since the start or the last break.
    moving: bool,
}

impl Speed {
    fn add(&mut self, now: Instant, bytes: u64) -> Option<f64> {
        if let Some(&(_, last)) = self.samples.last() {
            if bytes < last {
                self.samples.clear();
                self.moving = false;
            } else if bytes > last && !self.moving {
                // The first step may hold what an earlier try has left on the
                // disk, which did not come over the connection now.
                self.samples.clear();
                self.moving = true;
            }
        }
        self.samples.push((now, bytes));
        let old = |t: &Instant| now.duration_since(*t) > SPEED_OVER;
        let gone = self.samples.iter().take_while(|(t, _)| old(t)).count();
        self.samples.drain(..gone);
        let (t, first) = *self.samples.first()?;
        let s = now.duration_since(t).as_secs_f64();
        (self.moving && s > 0.5).then(|| (bytes - first) as f64 / s)
    }
}

struct App {
    view: View,
    painter: Painter,
    tx: Sender<Answer>,
    job: Option<Job>,
    latest: Option<Latest>,
    look: Option<Look>,
    /// When the folder text last changed, until it has been looked at.
    changed: Option<Instant>,
    /// The button that the mouse went down on.
    pressed: Option<Target>,
    started: Instant,
    caret_moved: Instant,
    quit: bool,
}

/// Opens the window. `uninstall` asks whether to remove Sortie from `dir`.
/// Without `scale` the window follows the screen's own.
pub fn run_gui(dir: PathBuf, uninstall: bool, scale: Option<f32>) -> Result<(), String> {
    // Without this Windows enlarges the finished picture, and text gets blurred.
    sdl2::hint::set("SDL_WINDOWS_DPI_AWARENESS", "permonitorv2");
    sdl2::hint::set("SDL_MOUSE_FOCUS_CLICKTHROUGH", "1");
    let sdl = sdl2::init().map_err(|e| format!("SDL init: {e}"))?;
    let video = sdl.video().map_err(|e| format!("SDL video: {e}"))?;
    let title = if uninstall {
        "Uninstall Sortie"
    } else {
        "Sortie Setup"
    };
    let scale = scale.unwrap_or_else(|| screen_scale(&video));
    let painter = Painter::new(scale)?;
    let (w, h) = (painter.canvas.w as u32, painter.canvas.h as u32);
    let window = video
        .window(title, w, h)
        .position_centered()
        .build()
        .map_err(|e| format!("SDL window: {e}"))?;
    let mut screen = window
        .into_canvas()
        .software()
        .build()
        .map_err(|e| format!("SDL canvas: {e}"))?;
    let creator = screen.texture_creator();
    let mut texture = creator
        .create_texture_streaming(PixelFormatEnum::ABGR8888, w, h)
        .map_err(|e| format!("SDL texture: {e}"))?;
    let mut events = sdl.event_pump().map_err(|e| format!("SDL events: {e}"))?;
    let cursor = |c| sdl2::mouse::Cursor::from_system(c).ok();
    let (arrow, hand, beam) = (
        cursor(SystemCursor::Arrow),
        cursor(SystemCursor::Hand),
        cursor(SystemCursor::IBeam),
    );
    let mut shown_cursor = None;

    let (tx, rx) = channel();
    let start = if uninstall {
        Screen::ConfirmUninstall { error: None }
    } else {
        Screen::Ready { error: None }
    };
    let now = Instant::now();
    let mut app = App {
        view: View::new(&dir.to_string_lossy(), start),
        painter,
        tx,
        job: None,
        latest: None,
        look: None,
        changed: (!uninstall).then_some(now),
        pressed: None,
        started: now,
        caret_moved: now,
        quit: false,
    };
    if !uninstall {
        ask_for_latest(app.tx.clone());
    }
    video.text_input().stop();
    let mut typing = false;
    let mut visible = true;

    while !app.quit {
        let frame = Instant::now();
        for event in events.poll_iter() {
            if let Event::Window { win_event, .. } = &event {
                match win_event {
                    WindowEvent::Minimized | WindowEvent::Hidden => visible = false,
                    WindowEvent::Restored | WindowEvent::Shown | WindowEvent::Exposed => {
                        visible = true;
                    }
                    WindowEvent::Leave => app.view.hover = None,
                    _ => {}
                }
            }
            app.event(event, &video);
        }
        app.answers(&rx);
        app.update();

        let wants_text = app.view.focus == Some(Target::Folder);
        if wants_text != typing {
            typing = wants_text;
            if typing {
                video.text_input().start();
            } else {
                video.text_input().stop();
            }
        }
        if shown_cursor != Some(app.view.hover) {
            shown_cursor = Some(app.view.hover);
            let cursor = match app.view.hover {
                None => &arrow,
                Some(Target::Folder) => &beam,
                Some(_) => &hand,
            };
            if let Some(cursor) = cursor {
                cursor.set();
            }
        }
        if visible {
            app.painter.draw(&app.view);
            let canvas = &app.painter.canvas;
            texture
                .update(None, &canvas.rgba, canvas.w * 4)
                .map_err(|e| format!("texture update: {e}"))?;
            screen.clear();
            screen
                .copy(&texture, None, None)
                .map_err(|e| format!("canvas copy: {e}"))?;
            screen.present();
        }
        std::thread::sleep(
            FRAME
                .saturating_sub(frame.elapsed())
                .max(Duration::from_millis(2)),
        );
    }
    Ok(())
}

/// How much larger than normal the screen shows things, as far as the window
/// still fits on it.
fn screen_scale(video: &sdl2::VideoSubsystem) -> f32 {
    // Elsewhere the number comes from the size of the glass and is often wrong.
    let wanted = if cfg!(windows) {
        video.display_dpi(0).map_or(1.0, |(dpi, _, _)| dpi / 96.0)
    } else {
        1.0
    };
    let most = video.display_usable_bounds(0).map_or(1.0, |r| {
        // The title bar needs room too.
        (r.width() as f32 / WIDTH).min((r.height() as f32 - 48.0) / HEIGHT)
    });
    wanted.clamp(1.0, 3.0).min(most.max(0.6))
}

fn ask_for_latest(tx: Sender<Answer>) {
    std::thread::spawn(move || {
        let temp = std::env::temp_dir().join("sortie-setup-meta");
        if let Ok(m) = fetch_manifest(&manifest_url(current_platform()), &temp) {
            let _ = tx.send(Answer::Latest(Latest {
                download_bytes: m.total_packed_size(),
                installed_bytes: m.total_size(),
                version: m.version,
            }));
        }
    });
}

/// What to tell the player about the folder, and whether it is a warning.
fn note_on(look: &Look, latest: Option<&Latest>) -> FolderNote {
    let note = |text: String, warn| FolderNote { text, warn };
    if let Some(why) = refuse_folder(&look.folder) {
        return note(why.to_owned(), true);
    }
    if let Some(version) = &look.installed {
        return note(
            format!("Sortie {version} is here. Only files that differ are downloaded."),
            false,
        );
    }
    let need = latest.map(|l| l.installed_bytes + DEFAULT_SPARE_BYTES);
    match (look.free, need) {
        (Some(free), Some(need)) if free < need => note(
            format!(
                "Not enough room: Sortie needs {}, and this disk has {} free.",
                size_text(need),
                size_text(free)
            ),
            true,
        ),
        _ if look.other_files => note(
            "This folder has other files in it. A folder just for Sortie is tidier.".to_owned(),
            true,
        ),
        (Some(free), Some(need)) => note(
            format!("Needs {}. {} free.", size_text(need), size_text(free)),
            false,
        ),
        (Some(free), None) => note(format!("{} free on this disk.", size_text(free)), false),
        _ => FolderNote::default(),
    }
}

impl App {
    fn event(&mut self, event: Event, video: &sdl2::VideoSubsystem) {
        let scale = self.painter.canvas.scale();
        let point = |x: i32, y: i32| (x as f32 / scale, y as f32 / scale);
        match event {
            Event::Quit { .. } => self.close(),
            Event::MouseMotion {
                x, y, mousestate, ..
            } => {
                let p = point(x, y);
                self.view.hover = self.view.at(p);
                if mousestate.left() && self.pressed == Some(Target::Folder) {
                    let at = self.painter.folder_char(&self.view, p.0);
                    self.view.folder.move_to(at, true);
                    self.caret_moved = Instant::now();
                }
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Left,
                x,
                y,
                clicks,
                ..
            } => {
                let p = point(x, y);
                self.pressed = self.view.at(p);
                self.view.show_focus = false;
                self.view.focus = self.pressed;
                if self.pressed == Some(Target::Folder) {
                    if clicks >= 2 {
                        self.view.folder.select_all();
                        self.pressed = None;
                    } else {
                        let at = self.painter.folder_char(&self.view, p.0);
                        self.view.folder.move_to(at, false);
                    }
                    self.caret_moved = Instant::now();
                }
            }
            Event::MouseButtonUp {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => {
                let over = self.view.at(point(x, y));
                if let Some(target) = self.pressed.take().filter(|t| Some(*t) == over) {
                    self.activate(target);
                }
            }
            Event::TextInput { text, .. } if self.editing() => {
                self.edit(|field| field.insert(&text));
            }
            Event::DropFile { filename, .. }
                if matches!(self.view.screen, Screen::Ready { .. }) && !self.view.browsing =>
            {
                let dropped = PathBuf::from(filename);
                let folder = if dropped.is_dir() {
                    Some(dropped.as_path())
                } else {
                    dropped.parent()
                };
                if let Some(folder) = folder {
                    self.choose(&folder_for_game(folder));
                }
            }
            Event::KeyDown {
                keycode: Some(key),
                keymod,
                repeat,
                ..
            } => self.key(key, keymod, repeat, video),
            _ => {}
        }
    }

    fn editing(&self) -> bool {
        self.view.focus == Some(Target::Folder)
            && matches!(self.view.screen, Screen::Ready { .. })
            && !self.view.browsing
    }

    /// Changes the folder text, and looks at the new folder soon.
    fn edit(&mut self, change: impl FnOnce(&mut crate::field::TextField)) {
        let before = self.view.folder.text().to_owned();
        change(&mut self.view.folder);
        self.caret_moved = Instant::now();
        if self.view.folder.text() != before {
            self.changed = Some(Instant::now());
            self.view.screen = Screen::Ready { error: None };
        }
    }

    fn choose(&mut self, folder: &Path) {
        let text = folder.to_string_lossy().into_owned();
        self.edit(|field| field.set(&text));
    }

    fn key(&mut self, key: Keycode, mods: Mod, repeat: bool, video: &sdl2::VideoSubsystem) {
        let shift = mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        // AltGr counts as Ctrl and Alt on Windows; it types letters.
        let ctrl = mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD)
            && !mods.intersects(Mod::LALTMOD | Mod::RALTMOD);
        if self.editing() {
            let clipboard = video.clipboard();
            let picked = self.view.folder.selected().map(str::to_owned);
            let done = match key {
                Keycode::A if ctrl => {
                    self.edit(|f| f.select_all());
                    true
                }
                Keycode::C | Keycode::X if ctrl => {
                    if let Some(text) = picked {
                        let copied = clipboard.set_clipboard_text(&text).is_ok();
                        if key == Keycode::X && copied {
                            self.edit(|f| {
                                f.remove_selection();
                            });
                        }
                    }
                    true
                }
                Keycode::V if ctrl => {
                    self.paste(&clipboard);
                    true
                }
                Keycode::Insert if shift => {
                    self.paste(&clipboard);
                    true
                }
                Keycode::Backspace => {
                    self.edit(|f| f.backspace());
                    true
                }
                Keycode::Delete => {
                    self.edit(|f| f.delete());
                    true
                }
                Keycode::Left => {
                    self.edit(|f| f.left(shift));
                    true
                }
                Keycode::Right => {
                    self.edit(|f| f.right(shift));
                    true
                }
                Keycode::Home => {
                    self.edit(|f| f.move_to(0, shift));
                    true
                }
                Keycode::End => {
                    self.edit(|f| f.move_to(f.len(), shift));
                    true
                }
                Keycode::Space => true,
                _ => false,
            };
            if done {
                return;
            }
        }
        match key {
            Keycode::Tab => self.step_focus(shift),
            _ if repeat => {}
            Keycode::Escape => match self.view.screen {
                _ if self.view.browsing => {}
                Screen::Installing { .. } => self.activate(Target::Secondary),
                _ => self.close(),
            },
            Keycode::Return | Keycode::KpEnter => {
                let target = match self.view.focus {
                    None | Some(Target::Folder | Target::Desktop | Target::Launch) => {
                        Target::Primary
                    }
                    Some(t) => t,
                };
                // Enter never stops a download by accident.
                let stray = self.view.focus.is_none() && target == Target::Secondary;
                if !stray && self.view.targets().iter().any(|(t, _)| *t == target) {
                    self.activate(target);
                }
            }
            Keycode::Space => {
                if let Some(t) = self.view.focus
                    && self.view.targets().iter().any(|(k, _)| *k == t)
                {
                    self.activate(t);
                }
            }
            _ => {}
        }
    }

    fn paste(&mut self, clipboard: &sdl2::clipboard::ClipboardUtil) {
        if let Ok(text) = clipboard.clipboard_text() {
            self.edit(|f| f.insert(text.trim()));
        }
    }

    fn step_focus(&mut self, back: bool) {
        let targets: Vec<Target> = self.view.targets().into_iter().map(|(t, _)| t).collect();
        if targets.is_empty() {
            return;
        }
        let n = targets.len();
        let now = targets.iter().position(|t| Some(*t) == self.view.focus);
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(k), false) => (k + 1) % n,
            (Some(k), true) => (k + n - 1) % n,
        };
        self.view.focus = Some(targets[next]);
        self.view.show_focus = true;
        self.caret_moved = Instant::now();
        if targets[next] == Target::Folder {
            self.view.folder.select_all();
        }
    }

    fn close(&mut self) {
        // Moving files into place takes a moment and must not be cut short.
        if let Some(job) = &self.job {
            if job.phase() > Phase::Download {
                return;
            }
            job.progress.cancel();
        }
        self.quit = true;
    }

    fn show(&mut self, screen: Screen) {
        self.view.screen = screen;
        self.view.focus = None;
        self.view.show_focus = false;
        self.view.hover = None;
        self.pressed = None;
    }

    fn activate(&mut self, target: Target) {
        match target {
            Target::Folder => {}
            Target::Browse => self.browse(),
            Target::Default => self.choose(&default_install_dir()),
            Target::Desktop => self.view.desktop_icon = !self.view.desktop_icon,
            Target::Launch => self.view.launch = !self.view.launch,
            Target::Secondary => match &self.job {
                Some(job) if job.phase() <= Phase::Download => job.progress.cancel(),
                Some(_) => {}
                None => self.close(),
            },
            Target::Primary => match self.view.screen {
                Screen::Ready { .. } => self.install(),
                Screen::Installing { .. } => {}
                Screen::Done => self.start_game(),
                Screen::ConfirmUninstall { .. } => {
                    let dir = typed_folder(self.view.folder.text());
                    match uninstall_files(&dir) {
                        Ok(()) => self.show(Screen::Uninstalled),
                        Err(why) => self.show(Screen::ConfirmUninstall { error: Some(why) }),
                    }
                }
                Screen::Uninstalled => self.quit = true,
            },
        }
    }

    fn browse(&mut self) {
        self.view.browsing = true;
        self.view.hover = None;
        let now = typed_folder(self.view.folder.text());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let start = now.ancestors().skip(1).find(|a| a.is_dir());
            let _ = tx.send(Answer::Picked(platform::pick_folder(start)));
        });
    }

    fn start_game(&mut self) {
        match launch_game(&typed_folder(self.view.folder.text())) {
            Ok(()) => self.quit = true,
            Err(why) => self.show(Screen::Ready { error: Some(why) }),
        }
    }

    fn install(&mut self) {
        let dir = typed_folder(self.view.folder.text());
        if let Some(why) = refuse_folder(&dir) {
            self.show(Screen::Ready {
                error: Some(why.to_owned()),
            });
            return;
        }
        let job = Job {
            progress: StageProgress::default(),
            phase: Arc::default(),
            speed: Speed::default(),
        };
        let (progress, phase) = (job.progress.clone(), job.phase.clone());
        let (tx, desktop) = (self.tx.clone(), self.view.desktop_icon);
        self.job = Some(job);
        self.show(Screen::Installing {
            phase: Phase::List,
            done_bytes: 0,
            total_bytes: 0,
            speed: None,
            waiting: false,
            cancelling: false,
        });
        std::thread::spawn(move || {
            let result = install_from_remote(&dir, desktop, &progress, &|p| {
                phase.store(p as u8, Ordering::Relaxed);
            });
            let _ = tx.send(Answer::Installed(result));
        });
    }

    fn answers(&mut self, rx: &Receiver<Answer>) {
        while let Ok(answer) = rx.try_recv() {
            match answer {
                Answer::Latest(latest) => {
                    self.view.version.clone_from(&latest.version);
                    self.view.download_bytes = Some(latest.download_bytes);
                    self.latest = Some(latest);
                }
                Answer::Looked(look) => {
                    if look.folder == typed_folder(self.view.folder.text()) {
                        self.look = Some(look);
                    }
                }
                Answer::Picked(picked) => {
                    self.view.browsing = false;
                    match picked {
                        Ok(Some(folder)) => self.choose(&folder_for_game(&folder)),
                        Ok(None) => {}
                        Err(why) => self.view.screen = Screen::Ready { error: Some(why) },
                    }
                }
                Answer::Installed(result) => {
                    let cancelled = self.job.take().is_some_and(|j| j.progress.is_cancelled());
                    self.changed = Some(Instant::now());
                    match result {
                        Ok(version) => {
                            self.view.version = version;
                            self.show(Screen::Done);
                            if self.view.launch {
                                self.start_game();
                            }
                        }
                        Err(_) if cancelled => self.show(Screen::Ready { error: None }),
                        Err(why) => self.show(Screen::Ready { error: Some(why) }),
                    }
                }
            }
        }
    }

    fn update(&mut self) {
        let now = Instant::now();
        self.view.time = now.duration_since(self.started).as_secs_f32();
        self.view.caret_rest = now.duration_since(self.caret_moved).as_secs_f32();
        if self
            .changed
            .is_some_and(|t| now.duration_since(t) > LOOK_AFTER)
        {
            self.changed = None;
            let folder = typed_folder(self.view.folder.text());
            let tx = self.tx.clone();
            // A folder on the network may take seconds to answer.
            std::thread::spawn(move || {
                let real = refuse_folder(&folder).is_none();
                let _ = tx.send(Answer::Looked(Look {
                    installed: platform::installed_version(&folder).filter(|_| real),
                    other_files: real && platform::has_other_files(&folder),
                    free: platform::free_bytes(&folder).filter(|_| real),
                    folder,
                }));
            });
        }
        let folder = typed_folder(self.view.folder.text());
        let look = self.look.as_ref().filter(|l| l.folder == folder);
        self.view.update = look.is_some_and(|l| l.installed.is_some());
        self.view.note =
            look.map_or_else(FolderNote::default, |l| note_on(l, self.latest.as_ref()));

        if let Some(job) = &mut self.job {
            let (done_bytes, total_bytes) = (job.progress.done_bytes(), job.progress.total_bytes());
            // What an earlier try has left on the disk was not loaded now.
            let speed = (total_bytes > 0)
                .then(|| job.speed.add(now, done_bytes))
                .flatten();
            self.view.screen = Screen::Installing {
                phase: job.phase(),
                done_bytes,
                total_bytes,
                speed,
                waiting: job.progress.is_waiting(),
                cancelling: job.progress.is_cancelled(),
            };
        }
    }
}

/// One of the screens with made-up numbers, for pictures of the window.
pub fn demo_view(state: &str, folder: &Path) -> Result<View, String> {
    let screen = match state {
        "ready" | "update" => Screen::Ready { error: None },
        "error" => Screen::Ready {
            error: Some(format!(
                "{}: Access is denied. (os error 5)",
                folder.join(".sortie-update").display()
            )),
        },
        "progress" => Screen::Installing {
            phase: Phase::Download,
            done_bytes: 282_000_000,
            total_bytes: 448_000_000,
            speed: Some(12.4e6),
            waiting: false,
            cancelling: false,
        },
        "done" => Screen::Done,
        "uninstall" => Screen::ConfirmUninstall { error: None },
        "removed" => Screen::Uninstalled,
        other => return Err(format!("unknown --demo-state `{other}`")),
    };
    let latest = Latest {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        download_bytes: 448_000_000,
        installed_bytes: 700_000_000,
    };
    let look = Look {
        folder: folder.to_owned(),
        installed: (state == "update").then(|| latest.version.clone()),
        other_files: false,
        free: Some(96_000_000_000),
    };
    let mut view = View::new(&folder.to_string_lossy(), screen);
    view.note = note_on(&look, Some(&latest));
    view.update = look.installed.is_some();
    view.download_bytes = Some(latest.download_bytes);
    Ok(view)
}

/// Installs or updates Sortie in `install_dir` from the newest release, and
/// returns its version. `at` is told when a part begins.
pub fn install_from_remote(
    install_dir: &Path,
    desktop_icon: bool,
    progress: &StageProgress,
    at: &dyn Fn(Phase),
) -> Result<String, String> {
    at(Phase::List);
    let url = manifest_url(current_platform());
    let temp = install_dir.join(".sortie-update/tmp");
    let manifest: Manifest = fetch_manifest(&url, &temp).map_err(|e| e.to_string())?;
    at(Phase::Download);
    let f_url = files_url(&manifest);
    let staged = stage_update(
        install_dir,
        &manifest,
        &f_url,
        progress,
        DEFAULT_SPARE_BYTES,
    )
    .map_err(|e| e.to_string())?;
    at(Phase::Place);
    prepare_swap(install_dir, "0.0.0", &manifest.version, &staged.plan)
        .map_err(|e| e.to_string())?;
    apply_swap(install_dir, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    confirm_launch(install_dir).map_err(|e| e.to_string())?;
    at(Phase::Register);
    register_install(
        install_dir,
        &manifest.version,
        desktop_icon,
        manifest.total_size(),
    )?;
    let _ = platform::ensure_helper_installed(install_dir);
    Ok(manifest.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_steady_and_starts_again_after_a_step_back() {
        let t = Instant::now();
        let mut s = Speed::default();
        assert_eq!(s.add(t, 0), None);
        let mut last = None;
        for k in 1..=100u32 {
            last = s.add(t + Duration::from_millis(100) * k, u64::from(k) * 1_000);
        }
        assert!((last.expect("speed") - 10_000.0).abs() < 1.0);
        assert_eq!(s.add(t + Duration::from_secs(11), 500), None);
        // 3 MB at once were on the disk already.
        assert_eq!(s.add(t + Duration::from_millis(11_033), 3_000_500), None);
        let after = s.add(t + Duration::from_millis(12_033), 3_010_500);
        assert!((after.expect("speed") - 10_000.0).abs() < 1.0);
    }

    #[test]
    fn the_note_warns_before_the_disk_is_full() {
        let dir = std::env::temp_dir().join("sortie-note");
        let latest = Latest {
            version: "1.0.0".to_owned(),
            download_bytes: 1,
            installed_bytes: 700_000_000,
        };
        let look = |free| Look {
            folder: dir.clone(),
            installed: None,
            other_files: false,
            free: Some(free),
        };
        assert!(note_on(&look(1_000_000), Some(&latest)).warn);
        assert!(!note_on(&look(9_000_000_000), Some(&latest)).warn);
    }
}
