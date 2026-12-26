//! Interactive SDL2 window for installing or uninstalling Sortie.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use sdl2::event::Event;
use sdl2::keyboard::Keycode;
use sdl2::mouse::MouseButton;
use sdl2::pixels::PixelFormatEnum;
use sortie_update::{
    DEFAULT_SPARE_BYTES, Manifest, StageProgress, apply_swap, confirm_launch, current_platform,
    fetch_manifest, files_url, manifest_url, prepare_swap, stage_update,
};

use crate::platform::{self, default_install_dir, launch_game, register_install, uninstall_files};
use crate::render::{Canvas, HEIGHT, LAYOUT, ScreenState, ViewModel, WIDTH, size_mb};

enum WorkerMsg {
    ManifestInfo(Result<(String, u64), String>),
    InstallDone(Result<String, String>),
}

/// Runs the interactive GUI installer (or uninstaller when `uninstall_dir` is Some).
pub fn run_gui(initial_dir: Option<PathBuf>, uninstall_dir: Option<PathBuf>) -> Result<(), String> {
    let sdl = sdl2::init().map_err(|e| format!("SDL init: {e}"))?;
    let video = sdl.video().map_err(|e| format!("SDL video: {e}"))?;
    let title = if uninstall_dir.is_some() {
        "Uninstall Sortie"
    } else {
        "Sortie Setup"
    };
    let window = video
        .window(title, WIDTH, HEIGHT)
        .position_centered()
        .build()
        .map_err(|e| format!("SDL window: {e}"))?;
    let mut sdl_canvas = window
        .into_canvas()
        .software()
        .build()
        .map_err(|e| format!("SDL canvas: {e}"))?;
    let creator = sdl_canvas.texture_creator();
    let mut texture = creator
        .create_texture_streaming(PixelFormatEnum::ABGR8888, WIDTH, HEIGHT)
        .map_err(|e| format!("SDL texture: {e}"))?;
    let mut events = sdl.event_pump().map_err(|e| format!("SDL events: {e}"))?;

    let mut canvas = Canvas::new()?;
    let install_dir = initial_dir.unwrap_or_else(default_install_dir);
    let mut vm = ViewModel {
        install_dir: install_dir.to_string_lossy().into_owned(),
        editing_dir: false,
        desktop_icon: true,
        state: match &uninstall_dir {
            Some(dir) => ScreenState::ConfirmUninstall {
                dir: dir.to_string_lossy().into_owned(),
            },
            None => ScreenState::Ready {
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                size_label: None,
            },
        },
        hover: (-1, -1),
    };

    let (tx, rx): (_, Receiver<WorkerMsg>) = channel();
    let mut active_progress: Option<(String, StageProgress)> = None;

    // Fetch latest manifest version/size in the background for the Ready screen.
    if uninstall_dir.is_none() {
        let tx_info = tx.clone();
        std::thread::spawn(move || {
            let platform = current_platform();
            let url = manifest_url(platform);
            let tmp = std::env::temp_dir().join("sortie-setup-meta");
            let msg = fetch_manifest(&url, &tmp)
                .map(|m| (m.version.clone(), m.total_packed_size()))
                .map_err(|e| e.to_string());
            let _ = tx_info.send(WorkerMsg::ManifestInfo(msg));
        });
    }

    'main: loop {
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. } => {
                    if let Some((_, p)) = &active_progress {
                        p.cancel();
                    }
                    break 'main;
                }
                Event::MouseMotion { x, y, .. } => {
                    vm.hover = (x, y);
                }
                Event::TextInput { text, .. } if vm.editing_dir => {
                    vm.install_dir.push_str(&text);
                }
                Event::KeyDown {
                    keycode: Some(key), ..
                } => match key {
                    Keycode::Escape => {
                        if vm.editing_dir {
                            vm.editing_dir = false;
                            video.text_input().stop();
                        } else if let Some((_, p)) = &active_progress {
                            p.cancel();
                        } else {
                            break 'main;
                        }
                    }
                    Keycode::Backspace if vm.editing_dir => {
                        vm.install_dir.pop();
                    }
                    Keycode::Return => {
                        if vm.editing_dir {
                            vm.editing_dir = false;
                            video.text_input().stop();
                        } else if handle_primary(&mut vm, &tx, &mut active_progress, &uninstall_dir)
                        {
                            break 'main;
                        }
                    }
                    Keycode::Space if !vm.editing_dir => {
                        if matches!(vm.state, ScreenState::Ready { .. } | ScreenState::Error(_)) {
                            vm.desktop_icon = !vm.desktop_icon;
                        }
                    }
                    _ => {}
                },
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    let locked = matches!(
                        vm.state,
                        ScreenState::Installing { .. }
                            | ScreenState::Done { .. }
                            | ScreenState::ConfirmUninstall { .. }
                            | ScreenState::Uninstalled
                    );
                    if !locked && LAYOUT.dir_box.contains(x, y) {
                        vm.editing_dir = true;
                        video.text_input().start();
                    } else {
                        if vm.editing_dir {
                            vm.editing_dir = false;
                            video.text_input().stop();
                        }
                        if !locked && LAYOUT.reset_btn.contains(x, y) {
                            vm.install_dir = default_install_dir().to_string_lossy().into_owned();
                        } else if !locked && LAYOUT.desktop_chk.contains(x, y) {
                            vm.desktop_icon = !vm.desktop_icon;
                        } else if LAYOUT.primary_btn.contains(x, y) {
                            if handle_primary(&mut vm, &tx, &mut active_progress, &uninstall_dir) {
                                break 'main;
                            }
                        } else if LAYOUT.secondary_btn.contains(x, y)
                            && !matches!(
                                vm.state,
                                ScreenState::Installing { .. } | ScreenState::Uninstalled
                            )
                        {
                            break 'main;
                        }
                    }
                }
                _ => {}
            }
        }

        // Poll background worker messages.
        loop {
            match rx.try_recv() {
                Ok(WorkerMsg::ManifestInfo(Ok((version, bytes)))) => {
                    if matches!(vm.state, ScreenState::Ready { .. }) {
                        vm.state = ScreenState::Ready {
                            version: Some(version),
                            size_label: Some(size_mb(bytes)),
                        };
                    }
                }
                Ok(WorkerMsg::ManifestInfo(Err(_))) => {}
                Ok(WorkerMsg::InstallDone(Ok(version))) => {
                    active_progress = None;
                    vm.state = ScreenState::Done { version };
                }
                Ok(WorkerMsg::InstallDone(Err(why))) => {
                    active_progress = None;
                    if why == "Cancelled." {
                        vm.state = ScreenState::Ready {
                            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                            size_label: None,
                        };
                    } else {
                        vm.state = ScreenState::Error(why);
                    }
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }

        if let Some((ver, p)) = &active_progress {
            vm.state = ScreenState::Installing {
                version: ver.clone(),
                done_bytes: p.done_bytes(),
                total_bytes: p.total_bytes(),
                files_done: p.files_done(),
                files_total: p.files_total(),
                waiting: p.is_waiting(),
            };
        }

        canvas.draw(&vm);
        texture
            .update(None, &canvas.rgba, (WIDTH * 4) as usize)
            .map_err(|e| format!("texture update: {e}"))?;
        sdl_canvas.clear();
        sdl_canvas
            .copy(&texture, None, None)
            .map_err(|e| format!("canvas copy: {e}"))?;
        sdl_canvas.present();

        std::thread::sleep(Duration::from_millis(16));
    }

    Ok(())
}

/// Handles clicking the primary action button. Returns `true` if the window
/// should close.
fn handle_primary(
    vm: &mut ViewModel,
    tx: &std::sync::mpsc::Sender<WorkerMsg>,
    active_progress: &mut Option<(String, StageProgress)>,
    uninstall_dir: &Option<PathBuf>,
) -> bool {
    match &vm.state {
        ScreenState::Ready { .. } | ScreenState::Error(_) => {
            let dir = PathBuf::from(vm.install_dir.trim());
            if dir.as_os_str().is_empty() {
                vm.state = ScreenState::Error("Choose an installation folder first.".to_owned());
                return false;
            }
            let ver_hint = match &vm.state {
                ScreenState::Ready {
                    version: Some(v), ..
                } => v.clone(),
                _ => env!("CARGO_PKG_VERSION").to_owned(),
            };
            let desktop = vm.desktop_icon;
            let progress = StageProgress::default();
            let worker_p = progress.clone();
            let tx_done = tx.clone();
            *active_progress = Some((ver_hint.clone(), progress));
            vm.state = ScreenState::Installing {
                version: ver_hint,
                done_bytes: 0,
                total_bytes: 0,
                files_done: 0,
                files_total: 0,
                waiting: false,
            };
            std::thread::spawn(move || {
                let res = install_from_remote(&dir, desktop, &worker_p);
                let _ = tx_done.send(WorkerMsg::InstallDone(res));
            });
            false
        }
        ScreenState::Installing { .. } => {
            if let Some((_, p)) = active_progress {
                p.cancel();
            }
            false
        }
        ScreenState::Done { .. } => {
            let dir = PathBuf::from(vm.install_dir.trim());
            if let Err(e) = launch_game(&dir) {
                vm.state = ScreenState::Error(e);
                return false;
            }
            true
        }
        ScreenState::ConfirmUninstall { .. } => {
            let dir = uninstall_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from(vm.install_dir.trim()));
            match uninstall_files(&dir) {
                Ok(()) => vm.state = ScreenState::Uninstalled,
                Err(e) => vm.state = ScreenState::Error(e),
            }
            false
        }
        ScreenState::Uninstalled => true,
    }
}

/// Performs a full or delta installation from the configured manifest URL into `dir`.
pub fn install_from_remote(
    install_dir: &Path,
    desktop_icon: bool,
    progress: &StageProgress,
) -> Result<String, String> {
    let platform = current_platform();
    let url = manifest_url(platform);
    let temp = install_dir.join(".sortie-update/tmp");
    let manifest: Manifest = fetch_manifest(&url, &temp).map_err(|e| e.to_string())?;
    let f_url = files_url(&manifest);
    let staged = stage_update(
        install_dir,
        &manifest,
        &f_url,
        progress,
        DEFAULT_SPARE_BYTES,
    )
    .map_err(|e| e.to_string())?;
    prepare_swap(install_dir, "0.0.0", &manifest.version, &staged.plan)
        .map_err(|e| e.to_string())?;
    apply_swap(install_dir, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    confirm_launch(install_dir).map_err(|e| e.to_string())?;
    register_install(
        install_dir,
        &manifest.version,
        desktop_icon,
        manifest.total_size(),
    )?;
    let _ = platform::ensure_helper_installed(install_dir);
    Ok(manifest.version)
}
