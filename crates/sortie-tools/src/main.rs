//! `sortie-tools`: developer tools.
//!
//! * `shots` renders every verification scene headlessly into an offscreen
//!   render target at a fixed size and scene time, and writes PNGs.
//! * `golden` does the same and compares each image against the committed
//!   golden image in `tests/golden/` (or replaces them with `--update`).
//! * `cockpit-views` renders a 3D cockpit looking in seven directions.
//! * `people-views` renders contact sheets of the people of the airbase.
//! * `escape-views` renders moments of an ejection side by side.
//! * `jet-views` renders an aircraft in named poses from named sides.
//! * `sky-views` renders a contact sheet of the sky at set sun heights.
//! * `sky-lapse` plays an evening in one view and looks for jumps.
//! * `online-trip` flies computer pilots over a real network connection.
//! * `compare` compares two PNG files.
//! * `bake-font` bakes the B612 UI fonts into a distance-field atlas.
//!
//! Reference renderer: Mesa llvmpipe through SDL's offscreen driver
//! (`SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1`), which needs no
//! display or GPU.

#![forbid(unsafe_code)]

mod args;
mod bake;
mod cockpit_views;
mod escape_views;
mod font_bake;
mod harness;
mod jet_views;
mod lod_check;
mod map_views;
mod online_trip;
mod people_views;
mod pictures;
mod sky_lapse;
mod sky_views;
mod validate;

use std::process::ExitCode;

use sortie_render::capture::{self, Tolerance};
use sortie_render::title_card::{ARRIVAL_S, TitleCard};

use crate::args::{Command, CompareArgs, GoldenArgs, RenderArgs};
use crate::harness::{Harness, HarnessError};

fn main() -> ExitCode {
    let command = match args::parse(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("sortie-tools: {e}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    if let Err(e) = sortie_core::logging::init() {
        eprintln!("sortie-tools: {e}");
    }
    let result = match command {
        Command::Help => {
            eprintln!("{}", args::USAGE);
            Ok(true)
        }
        Command::Shots(a) => shots(&a).map(|()| true),
        Command::Golden(a) => golden(&a),
        Command::TitleCard(a) => title_card(&a).map(|()| true),
        Command::JetViews(a) if a.check_lods => lod_check::run(&a),
        Command::JetViews(a) => jet_views::run(&a).map(|()| true),
        Command::SkyViews(a) => sky_views::run(&a).map(|()| true),
        Command::MapViews(a) => map_views::run(&a).map(|()| true),
        Command::SkyLapse(a) => sky_lapse::run(&a),
        Command::CockpitViews(a) => cockpit_views::run(&a).map(|()| true),
        Command::PeopleViews(a) => people_views::run(&a).map(|()| true),
        Command::EscapeViews(a) => escape_views::run(&a).map(|()| true),
        Command::OnlineTrip(a) => match online_trip::run(&a) {
            Ok(good) => Ok(good),
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::from(2);
            }
        },
        Command::Compare(a) => compare(&a),
        Command::Bake(a) => match bake::run(&a) {
            Ok(_) => Ok(true),
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::from(2);
            }
        },
        Command::StripFarModels(dir) => match pictures::strip_far_models(&dir) {
            Ok(()) => Ok(true),
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::from(2);
            }
        },
        Command::BakeFont(a) => match font_bake::run(&a) {
            Ok(()) => Ok(true),
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::from(2);
            }
        },
        Command::ValidateModel(a) => match validate::run(&a) {
            Ok(ok) => Ok(ok),
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::from(2);
            }
        },
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::from(2)
        }
    }
}

fn shots(a: &RenderArgs) -> Result<(), HarnessError> {
    let mut harness = Harness::new(a.api, a.width, a.height)?;
    for scene in sortie_render::scene::TestScene::ALL {
        let image = harness.render(scene, a.time_s)?;
        let path = a.out_dir.join(format!("{}.png", scene.name()));
        capture::write_png(&path, &image)?;
        tracing::info!("{} -> {}", scene.name(), path.display());
    }
    Ok(())
}

/// Saves the opening card while it builds up and when it is finished.
fn title_card(a: &RenderArgs) -> Result<(), HarnessError> {
    let mut harness = Harness::new(a.api, a.width, a.height)?;
    let mut card = TitleCard::default();
    for part in 1..=5_u8 {
        let time_s = ARRIVAL_S * f32::from(part) / 5.0;
        let image = harness.title_card(&mut card, time_s)?;
        let path = a.out_dir.join(format!("title-{part}.png"));
        capture::write_png(&path, &image)?;
        tracing::info!("{time_s:.2} s -> {}", path.display());
    }
    Ok(())
}

/// Returns `Ok(false)` when any scene differs from its golden image.
fn golden(a: &GoldenArgs) -> Result<bool, HarnessError> {
    let mut harness = Harness::new(a.render.api, a.render.width, a.render.height)?;
    let label = harness.label();
    let mut all_ok = true;
    use sortie_render::scene::TestScene;
    let scenes = TestScene::GOLDEN_BASE
        .into_iter()
        .chain(TestScene::GOLDEN_NORDLAND)
        .chain(TestScene::GOLDEN_HIMALAYAS);
    for scene in scenes {
        let tol = match scene {
            TestScene::NordlandSea => Tolerance::CROSS_DRIVER_SEA,
            _ => Tolerance::CROSS_DRIVER,
        };
        let actual = harness.render(scene, a.render.time_s)?;
        let golden_path = a.golden_dir.join(format!("{}.png", scene.name()));
        if a.update {
            capture::write_png(&golden_path, &actual)?;
            tracing::info!("updated {} from {label}", golden_path.display());
            continue;
        }
        let actual_path = a.render.out_dir.join(format!("{}.png", scene.name()));
        capture::write_png(&actual_path, &actual)?;
        let expected = capture::read_png(&golden_path)?;
        let Some((diff, vis)) = capture::compare(&expected, &actual, &tol) else {
            tracing::error!(
                "{}: size {}x{} differs from golden {}x{}",
                scene.name(),
                actual.width,
                actual.height,
                expected.width,
                expected.height
            );
            all_ok = false;
            continue;
        };
        let diff_path = a.render.out_dir.join(format!("{}-diff.png", scene.name()));
        capture::write_png(&diff_path, &vis)?;
        let verdict = if diff.within(&tol) { "ok" } else { "FAIL" };
        tracing::info!(
            "{verdict} {} on {label}: max {} mean {:.3} outliers {:.3}% (limits: mean {:.1}, outliers {:.1}% over {})",
            scene.name(),
            diff.max_channel,
            diff.mean_channel,
            diff.outlier_fraction * 100.0,
            tol.max_mean_channel,
            tol.max_outlier_fraction * 100.0,
            tol.pixel_threshold,
        );
        all_ok &= diff.within(&tol);
    }
    Ok(all_ok)
}

fn compare(a: &CompareArgs) -> Result<bool, HarnessError> {
    let tol = Tolerance::CROSS_DRIVER;
    let first = capture::read_png(&a.first)?;
    let second = capture::read_png(&a.second)?;
    let Some((diff, vis)) = capture::compare(&first, &second, &tol) else {
        tracing::error!("image sizes differ");
        return Ok(false);
    };
    if let Some(path) = &a.diff_out {
        capture::write_png(path, &vis)?;
    }
    tracing::info!(
        "{}: max {} mean {:.3} outliers {:.3}%",
        if diff.within(&tol) {
            "within tolerance"
        } else {
            "DIFFERENT"
        },
        diff.max_channel,
        diff.mean_channel,
        diff.outlier_fraction * 100.0
    );
    Ok(diff.within(&tol))
}
