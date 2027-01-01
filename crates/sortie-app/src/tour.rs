//! `--tour`: a camera on rails in the cockpit and a hand on its switches, for
//! videos of the panel (`scripts/cockpit_videos.py`); nothing in the game uses
//! it.

use std::path::Path;

use glam::Vec3;
use serde::Deserialize;

/// The camera from `at` on; it glides to the next key.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Key {
    at: f32,
    /// From the design eye point: left, up and ahead, metres.
    eye: (f32, f32, f32),
    /// The point it looks at, in the same directions.
    aim: (f32, f32, f32),
    /// Height of the picture, degrees.
    fov: f32,
}

/// What the hand does with a control.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub enum Touch {
    /// To its next place, or the one before.
    Next,
    Back,
    Up,
    Down,
    /// Pushed, and let go after so many seconds.
    Hold(f32),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename = "Tour")]
struct Script {
    keys: Vec<Key>,
    /// When, the id of the control, and what.
    #[serde(default)]
    touches: Vec<(f32, String, Touch)>,
    /// Shows the ring and the name of a control while the hand is at it.
    #[serde(default)]
    names: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tour {
    script: Script,
    time_s: f32,
    /// How many of the touches are done.
    done: usize,
    let_go_s: Option<f32>,
}

/// The hand is at a control this long before it moves it, and after, seconds.
const REACH_S: f32 = 1.0;
const STAY_S: f32 = 1.6;

/// A hand that holds the camera never rests: metres, and Hz in three directions.
const SWAY_M: f32 = 0.0015;
const SWAY_HZ: Vec3 = Vec3::new(0.13, 0.17, 0.11);

impl Tour {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Self::read(&text)
    }

    fn read(text: &str) -> Result<Self, String> {
        let mut script: Script = ron::from_str(text).map_err(|e| e.to_string())?;
        if script.keys.is_empty() {
            return Err("it has no place for the camera".to_owned());
        }
        script.keys.sort_by(|a, b| a.at.total_cmp(&b.at));
        script.touches.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(Self {
            script,
            time_s: 0.0,
            done: 0,
            let_go_s: None,
        })
    }

    /// Goes on by `dt_s`. True if the hand lets go of what it held.
    pub fn step(&mut self, dt_s: f32) -> bool {
        self.time_s += dt_s;
        self.let_go_s.take_if(|at| self.time_s >= *at).is_some()
    }

    /// The next touch whose time has come.
    pub fn take_touch(&mut self) -> Option<(String, Touch)> {
        let (at, id, touch) = self.script.touches.get(self.done)?;
        if *at > self.time_s {
            return None;
        }
        self.done += 1;
        if let Touch::Hold(s) = touch {
            self.let_go_s = Some(at + s);
        }
        Some((id.clone(), *touch))
    }

    /// The control that the hand is at, if the tour shows names.
    pub fn at_hand(&self) -> Option<&str> {
        let near =
            |t: &&(f32, String, Touch)| (t.0 - REACH_S..=t.0 + STAY_S).contains(&self.time_s);
        // The next one counts as soon as the hand goes there.
        let t = self.script.touches.iter().rev().find(near)?;
        self.script.names.then_some(t.1.as_str())
    }

    /// Place of the camera, the point it looks at, and the height of its
    /// picture in degrees.
    pub fn view(&self) -> (Vec3, Vec3, f32) {
        let keys = &self.script.keys;
        let n = keys.iter().rposition(|k| k.at <= self.time_s).unwrap_or(0);
        let (a, b) = (keys[n], keys[(n + 1).min(keys.len() - 1)]);
        let x = ((self.time_s - a.at) / (b.at - a.at).max(1e-3)).clamp(0.0, 1.0);
        // Leaves and arrives softly.
        let x = x * x * x * (x * (6.0 * x - 15.0) + 10.0);
        let mix = |a, b| Vec3::from(a).lerp(Vec3::from(b), x);
        let swing = (SWAY_HZ * self.time_s * std::f32::consts::TAU + Vec3::new(0.0, 1.0, 2.0))
            .to_array()
            .map(f32::sin);
        (
            mix(a.eye, b.eye) + SWAY_M * Vec3::from(swing),
            mix(a.aim, b.aim),
            a.fov + (b.fov - a.fov) * x,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tour_glides_and_touches_in_time() {
        let mut tour = Tour::read(
            r#"Tour(
                keys: [
                    (at: 0.0, eye: (0.0, 0.0, 0.0), aim: (0.0, 0.0, 1.0), fov: 60.0),
                    (at: 2.0, eye: (0.5, 0.0, 0.0), aim: (0.0, -1.0, 1.0), fov: 30.0),
                ],
                touches: [(1.5, "battery", Next), (0.5, "lamp_test", Hold(0.5))],
            )"#,
        )
        .expect("a sound tour");
        let mut seen = Vec::new();
        for _ in 0..180 {
            if tour.step(1.0 / 60.0) {
                seen.push(("let go".to_owned(), tour.time_s));
            }
            while let Some((id, _)) = tour.take_touch() {
                seen.push((id, tour.time_s));
            }
        }
        let names: Vec<_> = seen.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(names, ["lamp_test", "let go", "battery"]);
        for (got, want) in seen.iter().zip([0.5, 1.0, 1.5]) {
            assert!((got.1 - want).abs() < 0.03, "{got:?}");
        }
        let (eye, aim, fov) = tour.view();
        assert!(eye.distance(Vec3::new(0.5, 0.0, 0.0)) < 0.01);
        assert_eq!((aim, fov), (Vec3::new(0.0, -1.0, 1.0), 30.0));
        assert!(Tour::read("Tour(keys: [])").is_err());
    }

    #[test]
    fn a_tour_names_what_the_hand_is_at_only_if_it_should() {
        let read = |names: bool| {
            Tour::read(&format!(
                r#"Tour(
                    keys: [(at: 0.0, eye: (0.0, 0.0, 0.0), aim: (0.0, 0.0, 1.0), fov: 60.0)],
                    touches: [(2.0, "battery", Next), (4.0, "apu", Next)],
                    names: {names},
                )"#
            ))
            .expect("a sound tour")
        };
        let mut tour = read(true);
        for (at_s, want) in [
            (0.5, None),
            (1.5, Some("battery")),
            (2.9, Some("battery")),
            (3.1, Some("apu")),
            (5.5, Some("apu")),
            (6.0, None),
        ] {
            tour.time_s = at_s;
            assert_eq!(tour.at_hand(), want, "{at_s}");
        }
        let mut plain = read(false);
        plain.time_s = 2.0;
        assert_eq!(plain.at_hand(), None);
    }
}
