//! What the setup window shows. It follows the game's menus: a flat night card
//! on the left, magenta for the main action and the route, and beside it a
//! picture from the game with a head-up display of the download.

use crate::canvas::{Canvas, Face, Picture, Rect, Rgb};
use crate::field::TextField;

pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 560.0;
/// The card, and the text on it.
const CARD: f32 = 420.0;
const LEFT: f32 = 32.0;
const TEXT: f32 = CARD - 2.0 * LEFT;

// The night colours of the game's menus and its head-up display.
const PAPER: Rgb = [26, 33, 30];
const INK: Rgb = [213, 220, 210];
const DIM: Rgb = [154, 166, 157];
const RULE: Rgb = [62, 73, 67];
const ACCENT: Rgb = [226, 118, 164];
const ACCENT_LIT: Rgb = [240, 148, 186];
const CAUTION: Rgb = [230, 160, 84];
const FIELD: Rgb = [17, 22, 20];
const PICKED: Rgb = [104, 56, 78];
const HUD: Rgb = [92, 255, 132];
const HUD_BACK: Rgb = [4, 10, 7];

const HERO: &[u8] = include_bytes!("../art/hero.png");

/// The jet of Sortie's icon, seen from above with its nose up.
const JET: [(f32, f32); 23] = [
    (0.0, -30.0),
    (1.6, -23.0),
    (2.8, -14.0),
    (5.0, -5.0),
    (18.0, 6.0),
    (18.0, 10.0),
    (5.0, 11.0),
    (4.6, 15.0),
    (11.0, 21.0),
    (11.0, 24.5),
    (3.6, 23.0),
    (2.6, 27.0),
    (-2.6, 27.0),
    (-3.6, 23.0),
    (-11.0, 24.5),
    (-11.0, 21.0),
    (-4.6, 15.0),
    (-5.0, 11.0),
    (-18.0, 10.0),
    (-18.0, 6.0),
    (-5.0, -5.0),
    (-2.8, -14.0),
    (-1.6, -23.0),
];

/// Route of the install, in points from the left and from the top of its box.
const ROUTE: [(f32, f32); 5] = [
    (8.0, 62.0),
    (60.0, 62.0),
    (150.0, 20.0),
    (270.0, 34.0),
    (340.0, 10.0),
];

/// Parts of an install, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Phase {
    /// Getting the list of files and comparing it with the folder.
    #[default]
    List,
    Download,
    Place,
    Register,
}

impl Phase {
    pub const ALL: [Self; 4] = [Self::List, Self::Download, Self::Place, Self::Register];

    fn label(self) -> &'static str {
        match self {
            Self::List => "Get the list of files",
            Self::Download => "Download and check the files",
            Self::Place => "Put the files in place",
            Self::Register => "Add Sortie to your programs",
        }
    }
}

/// Something that can be clicked, or reached with Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Folder,
    Browse,
    Default,
    Desktop,
    Launch,
    Primary,
    Secondary,
}

/// What is known about the folder in the field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderNote {
    pub text: String,
    /// Shown in the warning colour.
    pub warn: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    Ready {
        error: Option<String>,
    },
    Installing {
        phase: Phase,
        done_bytes: u64,
        total_bytes: u64,
        /// Bytes a second, once it is known.
        speed: Option<f64>,
        waiting: bool,
        cancelling: bool,
    },
    Done,
    ConfirmUninstall {
        error: Option<String>,
    },
    Uninstalled,
}

/// Everything one frame of the window shows.
#[derive(Debug, Clone)]
pub struct View {
    pub screen: Screen,
    pub folder: TextField,
    pub note: FolderNote,
    /// An older or the same Sortie is in the folder.
    pub update: bool,
    pub desktop_icon: bool,
    pub launch: bool,
    pub version: String,
    pub download_bytes: Option<u64>,
    pub hover: Option<Target>,
    pub focus: Option<Target>,
    /// The focus came from the keyboard, so it is marked.
    pub show_focus: bool,
    /// The folder window of the system is open.
    pub browsing: bool,
    /// Seconds since the window opened.
    pub time: f32,
    /// Seconds since the caret moved.
    pub caret_rest: f32,
}

impl View {
    pub fn new(folder: &str, screen: Screen) -> Self {
        Self {
            screen,
            folder: TextField::new(folder),
            note: FolderNote::default(),
            update: false,
            desktop_icon: true,
            launch: false,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            download_bytes: None,
            hover: None,
            focus: None,
            show_focus: false,
            browsing: false,
            time: 0.0,
            caret_rest: 0.0,
        }
    }

    /// What can be used now and where it is, in the order of the Tab key.
    pub fn targets(&self) -> Vec<(Target, Rect)> {
        if self.browsing {
            return vec![];
        }
        self.shown()
    }

    /// The same, with what waits for the folder window of the system.
    fn shown(&self) -> Vec<(Target, Rect)> {
        let primary = (Target::Primary, Rect::new(LEFT + 128.0, 452.0, 228.0, 44.0));
        let secondary = (Target::Secondary, Rect::new(LEFT, 452.0, 116.0, 44.0));
        match &self.screen {
            Screen::Ready { .. } => vec![
                (Target::Folder, FOLDER),
                (Target::Browse, Rect::new(LEFT, 188.0, 116.0, 32.0)),
                (Target::Default, Rect::new(LEFT + 128.0, 188.0, 116.0, 32.0)),
                (Target::Desktop, Rect::new(LEFT, 300.0, TEXT, 28.0)),
                (Target::Launch, Rect::new(LEFT, 332.0, TEXT, 28.0)),
                secondary,
                primary,
            ],
            Screen::Installing {
                phase, cancelling, ..
            } => {
                if *phase <= Phase::Download && !cancelling {
                    vec![secondary]
                } else {
                    vec![]
                }
            }
            Screen::Uninstalled => vec![primary],
            Screen::Done | Screen::ConfirmUninstall { .. } => vec![secondary, primary],
        }
    }

    pub fn at(&self, point: (f32, f32)) -> Option<Target> {
        self.targets()
            .into_iter()
            .find(|(_, r)| r.contains(point))
            .map(|(t, _)| t)
    }

    fn label(&self, target: Target) -> &'static str {
        match (target, &self.screen) {
            (Target::Browse, _) => "Browse...",
            (Target::Default, _) => "Default",
            (Target::Secondary, Screen::Installing { .. } | Screen::ConfirmUninstall { .. }) => {
                "Cancel"
            }
            (Target::Secondary, _) => "Close",
            (Target::Primary, Screen::Ready { error: Some(_) }) => "Try again",
            (Target::Primary, Screen::Ready { .. }) if self.update => "Update",
            (Target::Primary, Screen::Ready { .. }) => "Install",
            (Target::Primary, Screen::Done) => "Start Sortie",
            (Target::Primary, Screen::ConfirmUninstall { .. }) => "Remove Sortie",
            (Target::Primary, _) => "Close",
            _ => "",
        }
    }

    /// How much of the whole install is done, 0 to 1.
    fn flown(&self) -> f32 {
        match &self.screen {
            Screen::Installing {
                phase: Phase::List, ..
            } => 0.02,
            Screen::Installing {
                phase: Phase::Download,
                ..
            } => 0.05 + 0.85 * self.downloaded(),
            Screen::Installing {
                phase: Phase::Place,
                ..
            } => 0.93,
            Screen::Installing { .. } => 0.97,
            Screen::Done => 1.0,
            _ => 0.0,
        }
    }

    fn downloaded(&self) -> f32 {
        match &self.screen {
            Screen::Installing {
                phase,
                done_bytes,
                total_bytes,
                ..
            } => match phase {
                Phase::List => 0.0,
                Phase::Download if *total_bytes == 0 => 0.0,
                Phase::Download => (*done_bytes as f64 / *total_bytes as f64).min(1.0) as f32,
                _ => 1.0,
            },
            Screen::Done => 1.0,
            _ => 0.0,
        }
    }
}

const FOLDER: Rect = Rect::new(LEFT, 142.0, TEXT, 36.0);
const FOLDER_PAD: f32 = 10.0;
const FOLDER_SIZE: f32 = 14.0;

/// Draws the window.
#[derive(Debug)]
pub struct Painter {
    pub canvas: Canvas,
    hero: Picture,
}

impl Painter {
    pub fn new(scale: f32) -> Result<Self, String> {
        Ok(Self {
            canvas: Canvas::new(WIDTH, HEIGHT, scale)?,
            hero: Picture::from_png(HERO)?,
        })
    }

    /// Character of the folder field at `x` points from the left of the window.
    pub fn folder_char(&self, view: &View, x: f32) -> usize {
        let text = view.folder.text();
        let x = x - FOLDER.x - FOLDER_PAD + self.folder_scroll(view);
        let mut best = (f32::MAX, 0);
        let ends = text.char_indices().map(|(i, _)| i).chain([text.len()]);
        for (n, end) in ends.enumerate() {
            let off = (self.canvas.width(&text[..end], FOLDER_SIZE, Face::Regular) - x).abs();
            if off < best.0 {
                best = (off, n);
            }
        }
        best.1
    }

    /// How far the text in the field is moved left, to keep the caret in sight.
    fn folder_scroll(&self, view: &View) -> f32 {
        let caret = self.folder_width(view, view.folder.caret());
        (caret - (FOLDER.w - 2.0 * FOLDER_PAD)).max(0.0)
    }

    fn folder_width(&self, view: &View, chars: usize) -> f32 {
        let text: String = view.folder.text().chars().take(chars).collect();
        self.canvas.width(&text, FOLDER_SIZE, Face::Regular)
    }

    pub fn draw(&mut self, view: &View) {
        self.draw_picture(view);
        self.canvas.fill(Rect::new(0.0, 0.0, CARD, HEIGHT), PAPER);
        self.canvas.fill(Rect::new(CARD, 0.0, 1.0, HEIGHT), INK);
        match &view.screen {
            Screen::Ready { error } => self.draw_ready(view, error.as_deref()),
            Screen::Installing { .. } | Screen::Done => self.draw_install(view),
            Screen::ConfirmUninstall { error } => {
                self.heading("Uninstall", "Remove Sortie?", "From this folder:");
                let after = self.paragraph(view.folder.text(), 132.0, INK);
                let after = self.paragraph(
                    "Your settings, logbook, flight films and terrain packs stay.",
                    after + 16.0,
                    DIM,
                );
                if let Some(error) = error {
                    self.paragraph(error, after + 16.0, CAUTION);
                }
            }
            Screen::Uninstalled => {
                self.heading("Uninstall", "Sortie is removed", "Thank you for flying.");
                self.paragraph(
                    "Your settings, logbook, flight films and terrain packs are still there, in case you come back.",
                    132.0,
                    DIM,
                );
            }
        }
        for (target, r) in view.shown() {
            if !matches!(target, Target::Folder | Target::Desktop | Target::Launch) {
                self.draw_button(view, target, r);
            }
            if view.show_focus && view.focus == Some(target) && !view.browsing {
                self.canvas.outline(r.grown(4.0), 2.0, INK);
            }
        }
        let keys = match &view.screen {
            Screen::Ready { .. } => "Tab Next    Space Change    Enter Use    Esc Close",
            Screen::Installing { .. } => "The download goes on from here if it is interrupted.",
            _ => "Tab Next    Enter Use    Esc Close",
        };
        self.label(keys, 520.0, 12.0, Face::Regular, DIM);
    }

    fn label(&mut self, text: &str, y: f32, size: f32, face: Face, color: Rgb) {
        self.canvas.text(text, (LEFT, y), size, face, color);
    }

    fn heading(&mut self, page: &str, title: &str, below: &str) {
        self.label(&format!("Sortie / {page}"), 26.0, 12.0, Face::Regular, DIM);
        self.label(title, 46.0, 26.0, Face::Bold, INK);
        self.label(below, 84.0, 13.0, Face::Regular, DIM);
    }

    /// Writes lines under each other and returns where they end.
    fn paragraph(&mut self, text: &str, mut y: f32, color: Rgb) -> f32 {
        for line in self.canvas.wrap(text, TEXT, 13.0, Face::Regular) {
            self.label(&line, y, 13.0, Face::Regular, color);
            y += 19.0;
        }
        y
    }

    fn rule(&mut self, y: f32) {
        self.canvas.fill(Rect::new(LEFT, y, TEXT, 1.0), RULE);
    }

    fn draw_ready(&mut self, view: &View, error: Option<&str>) {
        let size = view
            .download_bytes
            .filter(|_| !view.update)
            .map_or(String::new(), |b| format!(", {} download", size_text(b)));
        let title = if view.update {
            "Update Sortie"
        } else {
            "Install Sortie"
        };
        self.heading("Setup", title, &format!("Version {}{size}", view.version));

        self.label("Folder", 118.0, 13.0, Face::Bold, INK);
        self.draw_folder(view);
        let (note, warn) = if view.browsing {
            ("Choose a folder in the other window.", false)
        } else {
            (view.note.text.as_str(), view.note.warn)
        };
        let lines = self.canvas.wrap(note, TEXT, 13.0, Face::Regular);
        for (k, line) in lines.iter().take(2).enumerate() {
            let y = 234.0 + 19.0 * k as f32;
            self.label(
                line,
                y,
                13.0,
                Face::Regular,
                if warn { CAUTION } else { DIM },
            );
        }

        self.rule(286.0);
        self.draw_check(300.0, "Shortcut on the desktop", view.desktop_icon);
        self.draw_check(332.0, "Start Sortie when it is ready", view.launch);
        self.rule(374.0);
        match error {
            Some(why) => {
                let lines = self.canvas.wrap(why, TEXT, 13.0, Face::Regular);
                for (k, line) in lines.iter().take(3).enumerate() {
                    self.label(line, 386.0 + 19.0 * k as f32, 13.0, Face::Regular, CAUTION);
                }
            }
            None => {
                self.paragraph(
                    "Installs for you only, without administrator rights. Sortie is free and open source.",
                    388.0,
                    DIM,
                );
            }
        }
    }

    fn draw_folder(&mut self, view: &View) {
        let active = view.focus == Some(Target::Folder) && !view.browsing;
        let r = FOLDER;
        self.canvas.fill(r, FIELD);
        let border = if active || view.hover == Some(Target::Folder) {
            INK
        } else {
            DIM
        };
        self.canvas.outline(r, 1.0, border);
        let inner = Rect::new(
            r.x + FOLDER_PAD - 1.0,
            r.y + 1.0,
            r.w - 2.0 * FOLDER_PAD + 3.0,
            r.h - 2.0,
        );
        let x = r.x + FOLDER_PAD - self.folder_scroll(view);
        if active && let Some((from, to)) = view.folder.selection() {
            let a = (x + self.folder_width(view, from)).max(inner.x);
            let b = (x + self.folder_width(view, to)).min(inner.x + inner.w);
            self.canvas
                .fill(Rect::new(a, r.y + 7.0, b - a, r.h - 14.0), PICKED);
        }
        self.canvas.text_in(
            view.folder.text(),
            (x, r.y + 9.0),
            FOLDER_SIZE,
            Face::Regular,
            INK,
            inner,
        );
        if active && view.caret_rest % 1.0 < 0.5 {
            let at = x + self.folder_width(view, view.folder.caret());
            self.canvas
                .fill(Rect::new(at, r.y + 8.0, 1.5, r.h - 16.0), ACCENT);
        }
    }

    fn draw_check(&mut self, y: f32, text: &str, on: bool) {
        let r = Rect::new(LEFT, y + 5.0, 18.0, 18.0);
        if on {
            self.canvas.fill(r, INK);
            self.draw_tick((r.x + 9.0, r.y + 9.0), PAPER);
        } else {
            self.canvas.outline(r, 1.0, INK);
        }
        self.canvas
            .text(text, (LEFT + 30.0, y + 5.0), 14.0, Face::Regular, INK);
    }

    fn draw_tick(&mut self, (x, y): (f32, f32), color: Rgb) {
        self.canvas
            .line((x - 5.0, y), (x - 1.0, y + 4.0), 2.0, color);
        self.canvas
            .line((x - 1.5, y + 4.0), (x + 5.0, y - 4.0), 2.0, color);
    }

    fn draw_button(&mut self, view: &View, target: Target, r: Rect) {
        let lit = view.hover == Some(target);
        let main = target == Target::Primary;
        let (back, text, face) = match (main, lit) {
            (true, false) => (ACCENT, PAPER, Face::Bold),
            (true, true) => (ACCENT_LIT, PAPER, Face::Bold),
            (false, true) => (INK, PAPER, Face::Regular),
            (false, false) => (PAPER, INK, Face::Regular),
        };
        let (back, text, border) = match (view.browsing, main) {
            (true, true) => (RULE, DIM, RULE),
            (true, false) => (PAPER, DIM, RULE),
            (false, _) => (back, text, if main { back } else { INK }),
        };
        self.canvas.fill(r, back);
        self.canvas.outline(r, 1.0, border);
        let label = view.label(target);
        let w = self.canvas.width(label, 14.0, face);
        let at = (r.x + (r.w - w) * 0.5, r.y + r.h * 0.5 - 9.0);
        self.canvas.text(label, at, 14.0, face, text);
    }

    fn draw_install(&mut self, view: &View) {
        let done = view.screen == Screen::Done;
        let version = format!("Version {}", view.version);
        if done {
            self.heading("Setup", "Ready for take-off", &version);
        } else {
            self.heading("Setup", "Installing Sortie", &version);
        }
        let mut now = None;
        let (big, line) = match &view.screen {
            Screen::Installing {
                phase,
                done_bytes,
                total_bytes,
                speed,
                waiting,
                cancelling,
            } => {
                now = Some(*phase);
                let line = if *cancelling {
                    "Stopping...".to_owned()
                } else if *waiting {
                    "No connection. Trying again...".to_owned()
                } else if *phase == Phase::Download && *total_bytes > 0 {
                    format!(
                        "{} of {}{}",
                        size_text(*done_bytes),
                        size_text(*total_bytes),
                        time_left(*total_bytes - *done_bytes.min(total_bytes), *speed)
                            .map_or(String::new(), |t| format!(", {t} left"))
                    )
                } else {
                    format!("{}...", phase.label())
                };
                (format!("{:.0} %", (view.flown() * 100.0).floor()), line)
            }
            _ => ("100 %".to_owned(), "Everything is in place.".to_owned()),
        };
        self.label(&big, 112.0, 40.0, Face::Bold, INK);
        self.label(&line, 166.0, 13.0, Face::Regular, DIM);
        self.draw_route(view.flown());

        self.rule(298.0);
        for (k, phase) in Phase::ALL.into_iter().enumerate() {
            let y = 312.0 + 30.0 * k as f32;
            let passed = done || now.is_some_and(|n| n > phase);
            let current = now == Some(phase);
            let mark = (LEFT + 9.0, y + 9.0);
            if passed {
                self.draw_tick(mark, INK);
            } else if current {
                let r = Rect::new(mark.0 - 4.0, mark.1 - 4.0, 8.0, 8.0);
                self.canvas.fill(r, ACCENT);
            } else {
                let r = Rect::new(mark.0 - 4.0, mark.1 - 4.0, 8.0, 8.0);
                self.canvas.outline(r, 1.0, DIM);
            }
            let (face, color) = match (current, passed) {
                (true, _) => (Face::Bold, INK),
                (_, true) => (Face::Regular, INK),
                _ => (Face::Regular, DIM),
            };
            self.canvas
                .text(phase.label(), (LEFT + 30.0, y), 14.0, face, color);
        }
    }

    /// The install as a route on a chart, with the jet where it is now.
    fn draw_route(&mut self, flown: f32) {
        let at = |p: (f32, f32)| (LEFT + p.0, 200.0 + p.1);
        let route = ROUTE.map(at);
        let long: f32 = route.windows(2).map(|w| gap(w[0], w[1])).sum();
        // Ahead of the jet the route is dashed.
        let mut d = flown * long;
        while d < long {
            let end = (d + 6.0).min(long);
            self.route_line(&route, d, end, 2.0, DIM);
            d += 11.0;
        }
        self.route_line(&route, 0.0, flown * long, 3.0, ACCENT);
        for p in route {
            let r = Rect::new(p.0 - 4.0, p.1 - 4.0, 8.0, 8.0);
            self.canvas.fill(r, PAPER);
            self.canvas.outline(r, 1.0, INK);
        }
        let (x, y) = along(&route, flown * long);
        // The nose turns from one leg to the next over a short way.
        let (from, to) = (
            along(&route, (flown * long - 9.0).max(0.0)),
            along(&route, (flown * long + 9.0).min(long)),
        );
        let (sin, cos) = (to.1 - from.1).atan2(to.0 - from.0).sin_cos();
        for (size, color) in [(0.62, PAPER), (0.48, INK)] {
            let jet = JET.map(|(px, py)| {
                let (fore, side) = (-py * size, px * size);
                (x + fore * cos - side * sin, y + fore * sin + side * cos)
            });
            self.canvas.polygon(&jet, color);
        }
    }

    fn route_line(&mut self, route: &[(f32, f32)], from: f32, to: f32, width: f32, color: Rgb) {
        let mut start = 0.0;
        for leg in route.windows(2) {
            let end = start + gap(leg[0], leg[1]);
            let (a, b) = (from.max(start), to.min(end));
            if a < b {
                self.canvas
                    .line(along(route, a), along(route, b), width, color);
            }
            start = end;
        }
    }

    fn draw_picture(&mut self, view: &View) {
        let t = view.time;
        let busy = matches!(view.screen, Screen::Installing { .. });
        // The jet rides the air a little, more while it is under way.
        let sway = if busy { 1.0 } else { 0.5 };
        let (dx, dy) = (
            0.010 * sway * (t * 0.43).sin(),
            0.012 * sway * (t * 0.71).sin(),
        );
        let to = Rect::new(CARD, 0.0, WIDTH - CARD, HEIGHT);
        let from = Rect::new(0.02 + dx, 0.02 + dy, 0.96, 0.96);
        let power = if busy { 0.34 } else { 0.16 };
        let beacon = (t * 0.9).fract() < 0.16;
        let gone = view.screen == Screen::Uninstalled;
        self.canvas.picture(&self.hero, to, from, |u, v, c| {
            let mut c = c;
            if u > 0.55 && v > 0.55 && v < 0.78 {
                // Only the bright part of this corner is flame.
                let hot = ((c[0].max(c[2]) - 110.0) / 110.0).clamp(0.0, 1.0);
                if hot > 0.0 {
                    let flow = (u * 60.0 - t * 31.0).sin() * 0.6 + (t * 47.0).sin() * 0.4;
                    c = c.map(|x| x * (1.0 + power * hot * flow));
                }
            }
            let off = (u - 0.235).hypot(v - 0.458);
            if off < 0.04 && !beacon {
                let red = (c[0] - c[1].max(c[2])).max(0.0);
                c[0] -= red * (1.0 - off / 0.04).sqrt();
            }
            if gone {
                let grey = (c[0] + c[1] + c[2]) * 0.2;
                c = [grey; 3];
            }
            c
        });
        if busy {
            self.draw_hud(view);
        }
    }

    /// Speed of the download on the left, how far it is on the right.
    fn draw_hud(&mut self, view: &View) {
        let Screen::Installing {
            speed,
            waiting,
            done_bytes,
            ..
        } = &view.screen
        else {
            return;
        };
        let speed = speed.filter(|_| !waiting).unwrap_or(0.0) / 1e6;
        let loaded = *done_bytes as f64 / 1e6;
        self.draw_tape(464.0, false, speed as f32, 1.0, &format!("{speed:.1}"));
        self.draw_tape(916.0, true, loaded as f32, 20.0, &format!("{loaded:.0}"));
        for (x, unit) in [(464.0, "MB/S"), (854.0, "MB LOADED")] {
            let w = self.canvas.width(unit, 12.0, Face::Mono);
            self.canvas
                .shade(Rect::new(x - 4.0, 224.0, w + 8.0, 20.0), HUD_BACK, 0.62);
            self.canvas.text(unit, (x, 226.0), 12.0, Face::Mono, HUD);
        }
    }

    /// An upright scale that rolls behind the number in the middle.
    fn draw_tape(&mut self, x: f32, right: bool, value: f32, step: f32, shown: &str) {
        const TOP: f32 = 24.0;
        const TALL: f32 = 196.0;
        const GAP: f32 = 22.0;
        let side = if right { -1.0 } else { 1.0 };
        let back = Rect::new(if right { x - 66.0 } else { x - 4.0 }, TOP, 70.0, TALL);
        self.canvas.shade(back, HUD_BACK, 0.62);
        let middle = TOP + TALL * 0.5;
        let first = (value / step).floor() as i32;
        for k in first - 7..=first + 7 {
            let y = middle - (k as f32 * step - value) / step * GAP;
            if k < 0 || y < TOP + 8.0 || y > TOP + TALL - 8.0 || (y - middle).abs() < 20.0 {
                continue;
            }
            let big = k % 2 == 0;
            let long = if big { 12.0 } else { 6.0 };
            self.canvas.line((x, y), (x + side * long, y), 1.2, HUD);
            if big {
                let text = format!("{:.0}", k as f32 * step);
                let w = self.canvas.width(&text, 12.0, Face::Mono);
                let at = if right { x - 18.0 - w } else { x + 18.0 };
                self.canvas
                    .text(&text, (at, y - 7.5), 12.0, Face::Mono, HUD);
            }
        }
        let r = Rect::new(back.x, middle - 14.0, back.w, 28.0);
        self.canvas.fill(r, HUD_BACK);
        self.canvas.outline(r, 1.2, HUD);
        let w = self.canvas.width(shown, 17.0, Face::Mono);
        let at = (r.x + (r.w - w) * 0.5, middle - 10.5);
        self.canvas.text(shown, at, 17.0, Face::Mono, HUD);
    }
}

fn gap(a: (f32, f32), b: (f32, f32)) -> f32 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// The point `d` along a line of several legs.
fn along(route: &[(f32, f32)], mut d: f32) -> (f32, f32) {
    for leg in route.windows(2) {
        let long = gap(leg[0], leg[1]);
        if d <= long {
            let t = d / long;
            return (
                leg[0].0 + (leg[1].0 - leg[0].0) * t,
                leg[0].1 + (leg[1].1 - leg[0].1) * t,
            );
        }
        d -= long;
    }
    route[route.len() - 1]
}

pub fn size_text(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1_000)),
        1_000_000..1_000_000_000 => format!("{} MB", bytes.div_ceil(1_000_000)),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// How long `bytes` take at `speed`, in words that do not jump every frame.
fn time_left(bytes: u64, speed: Option<f64>) -> Option<String> {
    let s = bytes as f64 / speed.filter(|s| *s > 1_000.0)?;
    Some(match s {
        s if s < 10.0 => "a few seconds".to_owned(),
        s if s < 60.0 => format!("{:.0} s", (s / 5.0).ceil() * 5.0),
        s if s < 5_400.0 => format!("{:.0} min", (s / 60.0).ceil()),
        s => format!("{:.0} h", (s / 3_600.0).ceil()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installing(phase: Phase, done_bytes: u64) -> Screen {
        Screen::Installing {
            phase,
            done_bytes,
            total_bytes: 1_000,
            speed: None,
            waiting: false,
            cancelling: false,
        }
    }

    #[test]
    fn nothing_to_click_overlaps_or_leaves_the_card() {
        for screen in [
            Screen::Ready { error: None },
            installing(Phase::Download, 5),
            Screen::Done,
            Screen::ConfirmUninstall { error: None },
            Screen::Uninstalled,
        ] {
            let targets = View::new("x", screen).targets();
            for (k, (a, r)) in targets.iter().enumerate() {
                assert!(r.x >= LEFT && r.x + r.w <= CARD - LEFT, "{a:?}");
                assert!(r.y > 0.0 && r.y + r.h < HEIGHT, "{a:?}");
                for (b, q) in &targets[k + 1..] {
                    let apart = r.x + r.w <= q.x
                        || q.x + q.w <= r.x
                        || r.y + r.h <= q.y
                        || q.y + q.h <= r.y;
                    assert!(apart, "{a:?} and {b:?}");
                }
            }
        }
    }

    #[test]
    fn files_going_into_place_cannot_be_interrupted() {
        assert!(
            !View::new("x", installing(Phase::Download, 1))
                .targets()
                .is_empty()
        );
        assert!(
            View::new("x", installing(Phase::Place, 1))
                .targets()
                .is_empty()
        );
    }

    #[test]
    fn the_jet_only_flies_forward() {
        let mut last = 0.0;
        for screen in [
            installing(Phase::List, 0),
            installing(Phase::Download, 0),
            installing(Phase::Download, 500),
            installing(Phase::Download, 1_000),
            installing(Phase::Place, 1_000),
            installing(Phase::Register, 1_000),
            Screen::Done,
        ] {
            let now = View::new("x", screen).flown();
            assert!(now > last && now <= 1.0, "{last} then {now}");
            last = now;
        }
    }

    #[test]
    fn a_click_in_the_folder_finds_its_letter() {
        let painter = Painter::new(1.0).expect("painter");
        let view = View::new("D:\\Games\\Sortie", Screen::Ready { error: None });
        assert_eq!(painter.folder_char(&view, 0.0), 0);
        assert_eq!(painter.folder_char(&view, CARD), 15);
        let third = FOLDER.x + FOLDER_PAD + painter.folder_width(&view, 3);
        assert_eq!(painter.folder_char(&view, third), 3);
    }

    #[test]
    fn every_screen_draws_at_every_scale() {
        for scale in [1.0, 1.5] {
            let mut painter = Painter::new(scale).expect("painter");
            for screen in [
                Screen::Ready {
                    error: Some("no room ".repeat(60)),
                },
                installing(Phase::Download, 2_000),
                Screen::Done,
                Screen::Uninstalled,
            ] {
                painter.draw(&View::new(&"long/".repeat(40), screen));
            }
        }
    }

    #[test]
    fn times_and_sizes_read_well() {
        assert_eq!(size_text(448_000_000), "448 MB");
        assert_eq!(size_text(1_250_000_000), "1.2 GB");
        assert_eq!(time_left(100, None), None);
        assert_eq!(time_left(42_000_000, Some(1e6)).as_deref(), Some("45 s"));
        assert_eq!(time_left(448_000_000, Some(1e6)).as_deref(), Some("8 min"));
    }
}
