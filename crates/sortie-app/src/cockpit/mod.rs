//! The panel of the player's jet: its switches, what they do, and the pointer
//! that works them.
//!
//! The flight itself keeps what a switch or knob sets, so the keyboard, a film
//! and the panel can never disagree. The cockpit only remembers what nobody
//! else knows: covers, pages of the screens, and switches without a system.

mod checklist;
mod pad;
mod pointing;
mod role;
mod screens;

use std::sync::Arc;

use pad::Glass;
use sortie_assets::displays::{DisplayPage, Displays, PAD, SCREENS};
use sortie_assets::{Control, ControlKind, ControlSite, ModelAsset};
use sortie_core::ramp::SwitchKind;
use sortie_render::aircraft::CabinLights;
use sortie_render::avionics::{Brightness, PanelPower, ScreenView};
use sortie_render::hud::HudMode;
use sortie_render::ui_overlay::ControlTag;

pub use checklist::Task;
#[cfg(test)]
pub use checklist::Which;
pub use pointing::Eye;
use role::set_rest;
pub use role::{Astray, Look, Places, Role};
use screens::{Ask, Camera, RANGES_NM, Screens};
use sortie_sim::systems::{KNOB_FULL, Panel, Switch};

/// Seconds the screens need for their start-up test (estimated).
const BOOT_S: f32 = 6.0;
/// Seconds a control needs from one end to the other.
const MOVE_S: f32 = 0.12;
/// Seconds a key press shows on the panel.
const PRESS_S: f32 = 0.15;
/// Holding the caution reset this long lights every lamp.
const LAMP_TEST_S: f32 = 0.6;
/// Keys on the glass below a screen that has no buttons round it.
const TOUCH_KEYS: usize = 5;
/// Number of the leftmost button of the row below a screen.
const LAST_OF_ROW: usize = 15;
/// How far one push of a key moves the antenna of the radar.
const TILT_STEP: u8 = 25;
/// Half a key, with its margin.
const KEY_M: f32 = 0.012;

/// The controls of a jet and where they are, the same for every flight.
#[derive(Debug, Clone, Default)]
pub struct Fittings {
    pub controls: Vec<Control>,
    /// From the design eye point; `None` for a control the model lacks.
    pub sites: Vec<Option<ControlSite>>,
    /// What the buttons round its screens do.
    pub displays: Displays,
    /// Screens with keys on their glass. Those follow the other controls and
    /// have no site of their own.
    glass: Vec<Glass>,
}

impl Fittings {
    /// Finds `controls` in the model of a cockpit.
    pub fn new(mut controls: Vec<Control>, model: &ModelAsset, displays: Displays) -> Self {
        let eye = model.empties.eye_point_cockpit;
        let site = |c: &Control| {
            let site = ControlSite::find(c, model)?;
            Some(ControlSite {
                centre_m: site.centre_m - eye,
                ..site
            })
        };
        let mut sites: Vec<_> = controls.iter().map(site).collect();
        let glass = if displays.name(DisplayPage::Entry).is_empty() {
            Vec::new()
        } else {
            Glass::of(model, controls.len())
        };
        for _ in &glass {
            controls.extend(pad::controls());
        }
        sites.resize(controls.len(), None);
        Self {
            sites,
            controls,
            displays,
            glass,
        }
    }

    /// The key on the glass that control `i` is, and its screen.
    fn pad_key(&self, i: usize) -> Option<(&Glass, usize)> {
        self.glass.iter().find_map(|g| Some((g, g.key(i)?)))
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.controls.iter().position(|c| c.id == id)
    }
}

/// Places at which a control rests: its stops, or steps of a tenth for a knob
/// that turns freely.
fn rests(c: &Control, role: Role) -> usize {
    // In some jets a knob does the work of a switch, and has its two places.
    let switch = matches!(role, Role::Panel(s) if !s.is_knob());
    if let Role::Range = role {
        return RANGES_NM.len();
    }
    if let Role::Panel(s) = role
        && let Some(places) = unmarked(s, c)
    {
        return places;
    }
    if c.kind == ControlKind::Knob && c.stops.len() == 2 && !switch {
        11
    } else {
        c.stops.len()
    }
}

/// How many places a switch has on a knob on which only the two ends are
/// marked. Jets differ in how many of them the knob has room for.
fn unmarked(s: Switch, c: &Control) -> Option<usize> {
    let places = s.stops().filter(|n| *n > 2)?;
    let ends = s.at_stop("min") == Some(0) && s.at_stop("max").is_some();
    let last = s.at_stop("max").map(usize::from) == Some(places - 1);
    (c.kind == ControlKind::Knob && c.stops.len() == 2 && ends && last).then_some(places)
}

/// How far a control is from its pose in the model at one of its rests.
fn place(c: &Control, role: Role, rest: usize) -> f32 {
    let rests = rests(c, role);
    if rests == c.stops.len() {
        return c.stops[rest].1;
    }
    let share = rest as f32 / (rests - 1) as f32;
    c.stops[0].1 + share * (c.stops[1].1 - c.stops[0].1)
}

/// One click or turn of the wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    /// To the next place, and round to the first after the last.
    Next,
    /// The other way round.
    Back,
    /// One place on, or none if it is the last.
    Up,
    Down,
}

impl Push {
    fn forward(self) -> bool {
        matches!(self, Self::Next | Self::Up)
    }

    fn step(self, at: usize, stops: usize) -> usize {
        match self {
            Self::Next => (at + 1) % stops,
            Self::Back => (at + stops - 1) % stops,
            Self::Up => (at + 1).min(stops - 1),
            Self::Down => at.saturating_sub(1),
        }
    }
}

/// The panel during a flight.
#[derive(Debug, Clone)]
pub struct Cockpit {
    fittings: Arc<Fittings>,
    roles: Vec<Role>,
    screens: Screens,
    /// Where the up-front keys are, for a jet that lights them by themselves.
    key_pad: [f32; 4],
    /// Rests that only the cockpit knows.
    own: Vec<usize>,
    /// Where each control is drawn, on its way to its stop.
    shown: Vec<f32>,
    /// The stop each control that springs back was pushed to, and for how
    /// many seconds it still looks so.
    pressed: Vec<(usize, f32)>,
    /// The control under the mouse button, and for how long.
    held: Option<(usize, f32)>,
    hovered: Option<usize>,
    weapon: HudMode,
    /// Cautions the pilot has seen, one bit each.
    seen: u128,
    /// Seconds since the screens got power.
    powered_s: f32,
    /// What moved last, for its sound.
    moved: Option<SwitchKind>,
    /// What had power in the last frame.
    power: Option<PanelPower>,
}

impl Default for Cockpit {
    fn default() -> Self {
        Self::new(Arc::default(), &Places::parked())
    }
}

impl Cockpit {
    /// The panel at the start of a flight, with every control in its place and
    /// every knob turned up.
    pub fn new(fittings: Arc<Fittings>, places: &Places) -> Self {
        let controls = &fittings.controls;
        let mut roles: Vec<Role> = controls.iter().map(Role::of).collect();
        // Touch keys below a screen stand for the row of buttons there, which
        // is numbered from the right.
        for side in 0..SCREENS {
            let of = |r: &&mut Role| matches!(r, Role::Screen(s, _) if *s == side);
            if roles.iter_mut().filter(of).count() == TOUCH_KEYS {
                for role in roles.iter_mut().filter(of) {
                    if let Role::Screen(_, number) = role {
                        *number = LAST_OF_ROW + 1 - *number;
                    }
                }
            }
        }
        let count = controls.len();
        let mut cockpit = Self {
            screens: Screens::new(&fittings.displays),
            key_pad: key_pad(&fittings, &roles),
            own: (controls.iter().zip(&roles))
                .map(|(c, r)| match r {
                    Role::Look(look) => look.usual(c, rests(c, *r)),
                    _ => 0,
                })
                .collect(),
            roles,
            shown: vec![0.0; count],
            pressed: vec![(0, 0.0); count],
            held: None,
            hovered: None,
            weapon: places.weapon,
            seen: 0,
            powered_s: BOOT_S,
            moved: None,
            power: None,
            fittings,
        };
        for i in 0..count {
            cockpit.shown[i] = cockpit.target(i, places);
        }
        cockpit
    }

    /// The panel of a new jet of the same kind.
    pub fn restart(&mut self, places: &Places) {
        *self = Self::new(Arc::clone(&self.fittings), places);
    }

    /// Something is under the pointer.
    pub fn is_hovered(&self) -> bool {
        self.hovered.is_some()
    }

    fn control(&self, i: usize) -> &Control {
        &self.fittings.controls[i]
    }

    /// Where control `i` is now. `None` if the model lacks it, or if it is a
    /// key on a screen that shows something else.
    fn site(&self, i: usize) -> Option<ControlSite> {
        let Some((glass, key)) = self.fittings.pad_key(i) else {
            return self.fittings.sites[i];
        };
        let lit = self.power.is_none_or(|p| p.screens) && self.booting().is_none();
        let place = self.screens.entry_place(glass.side).filter(|_| lit)?;
        Some(glass.site(key, place))
    }

    fn stop(&self, i: usize, places: &Places) -> usize {
        let c = self.control(i);
        if self.roles[i] == Role::Range {
            return self.screens.range(0);
        }
        self.roles[i]
            .stop(c, rests(c, self.roles[i]), places)
            .unwrap_or(self.own[i])
    }

    fn target(&self, i: usize, places: &Places) -> f32 {
        let c = self.control(i);
        if !c.spring_back || self.roles[i].starts().is_some() {
            return place(c, self.roles[i], self.stop(i, places));
        }
        let (stop, left_s) = self.pressed[i];
        let down = left_s > 0.0 || self.held.is_some_and(|h| h.0 == i);
        c.stops[if down { stop } else { 0 }].1
    }

    /// The cover over control `i`, if it is shut.
    fn shut_cover(&self, i: usize) -> Option<usize> {
        let cover = self.fittings.find(self.control(i).guard.as_deref()?)?;
        (self.own[cover] == 0).then_some(cover)
    }

    /// The switch under cover `i`.
    fn under(&self, i: usize) -> Option<usize> {
        let id = Some(self.control(i).id.as_str());
        let mut controls = self.fittings.controls.iter();
        controls.position(|c| c.guard.as_deref() == id)
    }

    /// Moves the drawn controls and runs the clocks of the screens.
    pub fn step(&mut self, places: &Places, power: PanelPower, dt_s: f32) {
        if power.screens {
            self.powered_s += dt_s;
        } else {
            self.powered_s = 0.0;
        }
        if self.power.is_some_and(|was| was != power) {
            self.moved = Some(SwitchKind::Relay);
        }
        self.power = Some(power);
        if places.weapon != self.weapon {
            self.weapon = places.weapon;
            self.screens.weapon_changed();
        }
        if let Some((_, s)) = &mut self.held {
            *s += dt_s;
        }
        for i in 0..self.shown.len() {
            let to = self.target(i, places);
            let places_of = self.control(i).stops.iter().map(|s| s.1);
            let (lo, hi) = places_of.fold((to, to), |(lo, hi), p| (lo.min(p), hi.max(p)));
            let most = (hi - lo) * dt_s / MOVE_S;
            self.shown[i] += (to - self.shown[i]).clamp(-most, most);
            let left_s = &mut self.pressed[i].1;
            *left_s = (*left_s - dt_s).max(0.0);
        }
    }

    /// Notes what the pointer is over. `None` if it is not over the panel.
    pub fn point(&mut self, eye: Option<&Eye>, at: Option<[f32; 2]>) {
        self.hovered = eye
            .zip(at)
            .and_then(|(eye, at)| {
                let sites: Vec<_> = (0..self.roles.len()).map(|i| self.site(i)).collect();
                eye.pick(at, &sites)
            })
            .map(|i| match self.under(i) {
                // An open cover does not hide its switch, a shut one does.
                Some(switch) if self.own[i] != 0 => self.nearer(eye, at, i, switch),
                _ => self.shut_cover(i).unwrap_or(i),
            });
    }

    /// Notes that the hand of a tour is at the control with this id, if the
    /// camera sees it.
    pub fn point_at(&mut self, eye: Option<&Eye>, id: Option<&str>) {
        self.hovered = id.and_then(|id| self.fittings.find(id)).filter(|i| {
            let site = self.site(*i);
            (eye.zip(site)).is_some_and(|(eye, s)| eye.project(&s).is_some_and(|s| s.is_visible()))
        });
    }

    /// Of an open cover and its switch, the one nearer to the pointer.
    fn nearer(
        &self,
        eye: Option<&Eye>,
        at: Option<[f32; 2]>,
        cover: usize,
        switch: usize,
    ) -> usize {
        let mut only = vec![None; self.fittings.sites.len()];
        only[switch] = self.fittings.sites[switch];
        let hit = eye.zip(at).and_then(|(eye, at)| eye.pick(at, &only));
        hit.unwrap_or(cover)
    }

    /// Works the control under the pointer.
    pub fn push(&mut self, push: Push, places: &mut Places) {
        if let Some(i) = self.hovered {
            if matches!(push, Push::Next) {
                self.held = Some((i, 0.0));
            }
            self.work(i, push, places);
        }
    }

    /// Shows a page on a screen, for tests.
    #[cfg(test)]
    pub fn open_page(&mut self, side: usize, page: DisplayPage) {
        self.screens.open(side, page);
    }

    /// Turns the control for `role`, for tests.
    #[cfg(test)]
    pub fn push_role(&mut self, role: Role, push: Push, places: &mut Places) {
        let i = self.roles.iter().position(|r| *r == role);
        self.work(i.expect("the jet has it"), push, places);
    }

    /// Works control `i`, for tests.
    #[cfg(test)]
    pub fn work_at(&mut self, i: usize, push: Push, places: &mut Places) {
        self.held = Some((i, 0.0));
        self.work(i, push, places);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.roles.len()
    }

    #[cfg(test)]
    pub fn displays(&self) -> &Displays {
        &self.fittings.displays
    }

    #[cfg(test)]
    pub fn role(&self, i: usize) -> Role {
        self.roles[i]
    }

    #[cfg(test)]
    pub fn id(&self, i: usize) -> &str {
        &self.control(i).id
    }

    /// Works the control with this id, and keeps hold of it if it `holds`.
    /// False if the jet has none.
    pub fn touch(&mut self, id: &str, push: Push, holds: bool, places: &mut Places) -> bool {
        let Some(i) = self.fittings.find(id) else {
            return false;
        };
        if holds {
            self.held = Some((i, 0.0));
        }
        self.work(i, push, places);
        true
    }

    /// The mouse button is up again.
    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// Works control `i`.
    fn work(&mut self, i: usize, push: Push, places: &mut Places) {
        let role = self.roles[i];
        if self.refusal(i, places).is_some() {
            return;
        }
        let before = (self.stop(i, places), *places);
        let rests = rests(self.control(i), role);
        let push = match (push, role) {
            // Such a knob has no last place.
            (Push::Up, Role::Panel(s)) if s.is_endless() => Push::Next,
            (Push::Down, Role::Panel(s)) if s.is_endless() => Push::Back,
            _ => push,
        };
        let to = push.step(before.0, rests);
        match role {
            Role::Weapon => places.step_weapon(push.forward()),
            Role::Flare => places.flare = true,
            Role::CautionReset => self.seen = u128::MAX,
            Role::Screen(side, number) => {
                let now = (places.weapon, places.armed);
                let displays = &self.fittings.displays;
                match self.screens.press(displays, side, number, now) {
                    None => {}
                    Some(Ask::Weapon) => places.step_weapon(true),
                    Some(Ask::Next(s)) => {
                        let count = match s {
                            Switch::BombCount => places.most_bombs,
                            _ => s.stops().unwrap_or(1) as u8,
                        };
                        let to = (places.panel.at(s) + 1) % count;
                        // The key does not switch the dispenser off.
                        let off = s == Switch::DispenserMode && to == 0;
                        places.panel.set(s, to + u8::from(off));
                    }
                    Some(Ask::Tilt(up)) => {
                        let at = places.panel.at(Switch::RadarElevation);
                        let to = if up {
                            at.saturating_add(TILT_STEP).min(KNOB_FULL)
                        } else {
                            at.saturating_sub(TILT_STEP)
                        };
                        places.panel.set(Switch::RadarElevation, to);
                    }
                }
            }
            Role::Page(side, page) => self.screens.open(side, page),
            Role::Tune(side, rocker) => self.screens.turn(side, rocker, push.forward()),
            Role::Camera(rocker) => self.screens.camera.turn(rocker, push.forward()),
            Role::Range => self.screens.set_range(0, to),
            Role::Ground => places.look_at_ground(),
            Role::Panel(s) if role.starts().is_none() => {
                set_rest(s, self.control(i), (to, rests), &mut places.panel);
            }
            Role::Cover => {
                self.own[i] = to;
                if to == 0
                    && let Some(under) = self.under(i)
                {
                    // Shutting it pushes the switch back.
                    self.own[under] = 0;
                    let role = self.roles[under];
                    if let Role::Panel(s) = role {
                        places.panel.set(s, s.flight());
                    } else if let Some(parked) = role.is_on(&Places::parked()) {
                        role.switch(places, parked);
                    }
                }
            }
            _ => match role.is_on(places) {
                Some(on) if to != before.0 => role.switch(places, !on),
                Some(_) => {}
                None => self.own[i] = to,
            },
        }
        let c = self.control(i);
        let (kind, springs) = (c.kind, c.spring_back);
        if springs {
            // Some spring back from two sides.
            let stop = if push.forward() { 1 } else { c.stops.len() - 1 };
            self.pressed[i] = (stop, PRESS_S);
        }
        if springs || self.stop(i, places) != before.0 || *places != before.1 {
            self.moved = Some(sound_of(kind));
        }
    }

    /// Why control `i` does nothing now.
    fn refusal(&self, i: usize, places: &Places) -> Option<&'static str> {
        (!places.armed && self.roles[i].is_weapon()).then_some("This jet is unarmed")
    }

    /// The control that moved since the last call, for its sound.
    pub fn take_moved(&mut self) -> Option<SwitchKind> {
        self.moved.take()
    }

    /// Notes that a key did what this control does, for its sound.
    pub fn key_moved(&mut self, role: Role) {
        if let Some(i) = self.roles.iter().position(|r| *r == role) {
            let kind = self.control(i).kind;
            self.pressed[i] = (1, PRESS_S);
            self.moved = Some(sound_of(kind));
        }
    }

    /// Where every control is drawn, in the order of the list.
    pub fn shown(&self) -> Arc<[f32]> {
        self.shown.as_slice().into()
    }

    /// The four screens as they are drawn.
    pub fn views(&self, weapon: HudMode, armed: bool) -> [ScreenView; SCREENS] {
        let displays = &self.fittings.displays;
        std::array::from_fn(|side| self.screens.view(displays, side, (weapon, armed)))
    }

    /// Whether a screen shows this page.
    pub fn shows(&self, page: DisplayPage, weapon: HudMode, armed: bool) -> bool {
        self.screens.shows(page, weapon, armed)
    }

    /// Name of the stop at which a control of the HUD stands, and how far a
    /// knob is turned up; `None` if the jet has not got it.
    pub fn look(&self, look: Look) -> Option<(&str, f32)> {
        let i = self.roles.iter().position(|r| *r == Role::Look(look))?;
        let c = self.control(i);
        let share = self.own[i] as f32 / (rests(c, self.roles[i]) - 1) as f32;
        let stop = c.stops.get(self.own[i]).map_or("", |s| s.0.as_str());
        Some((stop, share))
    }

    /// How far the screens are with their start-up test.
    pub fn booting(&self) -> Option<f32> {
        (self.powered_s < BOOT_S).then_some(self.powered_s / BOOT_S)
    }

    /// Every lamp is lit: the caution reset or the test button is held down.
    pub fn lamp_test(&self) -> bool {
        self.held.is_some_and(|(i, s)| match self.roles[i] {
            Role::CautionReset => s > LAMP_TEST_S,
            role => role == Role::Panel(Switch::LampTest),
        })
    }

    /// Whether the jet has a control for this switch.
    pub fn has_switch(&self, s: Switch) -> bool {
        self.roles.contains(&Role::Panel(s))
    }

    /// Whether only the buttons of a screen work a switch.
    pub fn has_key(&self, s: Switch) -> bool {
        let mut keys = self.screens.keys(&self.fittings.displays);
        !self.has_switch(s) && keys.any(|k| k == s)
    }

    /// Whether its screens can show this page.
    pub fn has_page(&self, page: DisplayPage) -> bool {
        !self.fittings.displays.name(page).is_empty()
    }

    /// Notes how many targets on the ground the camera can see.
    pub fn note_targets(&mut self, count: usize) {
        let camera = &mut self.screens.camera;
        camera.count = count;
        camera.target = camera.target.min(count);
    }

    /// How the camera for targets is set.
    pub fn camera(&self) -> Camera {
        let zoom = self.screens.range_of(DisplayPage::Sensor);
        self.screens.camera.zoomed(zoom)
    }

    /// Keeps the button down on which the mouse button rests.
    pub fn hold(&self, panel: &mut Panel) {
        if let Some((i, _)) = self.held
            && let Role::Panel(s) = self.roles[i]
            && s.springs()
            && self.roles[i].starts().is_none()
        {
            panel.set(s, 1);
        }
    }

    /// The lights in the cockpit as its knobs stand. Jets differ in which knob
    /// lights what.
    pub fn lights(&self, panel: &Panel) -> CabinLights {
        let own = |s, or| panel.knob(if self.has_switch(s) { s } else { or });
        CabinLights {
            front: own(Switch::LightInstruments, Switch::PanelLight),
            consoles: own(Switch::LightConsole, Switch::PanelLight),
            keys: panel.knob(Switch::LightKeys),
            flood_front: own(Switch::LightFloodInstruments, Switch::LightFlood),
            flood_consoles: panel.knob(Switch::LightFlood),
            chart: panel.knob(Switch::LightChart),
            key_pad: self.key_pad,
        }
    }

    /// How bright its screens and lamps are.
    pub fn brightness(&self, panel: &Panel) -> Brightness {
        Brightness {
            screens: panel.knob(Switch::LightDisplays),
            data: panel.knob(Switch::LightData),
            warnings: panel.knob(Switch::LightWarning),
            indexer: panel.knob(Switch::LightIndexer),
            threats: self.look(Look::Threats).map_or(1.0, |l| l.1),
            fuel_flow: self.look(Look::FuelFlow).map_or(1.0, |l| l.1),
        }
    }

    /// Whether a caution is on that the pilot has not seen yet. One that goes
    /// out and comes back is new.
    pub fn caution(&mut self, now: u128) -> bool {
        self.seen &= now;
        now & !self.seen != 0
    }

    /// Labels for the control under the pointer and for the one that is
    /// `wanted` next.
    pub fn tags(&self, eye: &Eye, places: &Places, wanted: Option<Role>) -> Vec<ControlTag> {
        let wanted = wanted.and_then(|r| self.wanted(r));
        let tag = |i: usize, named: bool| {
            let seen = eye.project(&self.site(i)?)?;
            let text = |s: String| if named { s } else { String::new() };
            Some(ControlTag {
                at: seen.at,
                radius: seen.radius,
                title: text(self.control(i).label.clone()),
                state: text(self.state(i, places)),
                wanted: wanted == Some(i),
            })
        };
        let ring = wanted.filter(|w| self.hovered != Some(*w));
        ring.and_then(|i| tag(i, false))
            .into_iter()
            .chain(self.hovered.and_then(|i| tag(i, true)))
            .collect()
    }

    /// The control to touch next for `role`: its cover, while that is shut.
    fn wanted(&self, role: Role) -> Option<usize> {
        let i = self.roles.iter().position(|r| *r == role)?;
        self.site(i)?;
        Some(self.shut_cover(i).unwrap_or(i))
    }

    /// Which way to look for the control of `role`, if it is out of sight.
    pub fn way_to(&self, eye: &Eye, role: Role) -> Option<&'static str> {
        let site = self.site(self.wanted(role)?)?;
        let visible = eye.project(&site).is_some_and(|s| s.is_visible());
        (!visible).then(|| eye.way_to(&site))
    }

    /// Whether the jet has a control for `role` that can be clicked.
    pub fn has(&self, role: Role) -> bool {
        self.wanted(role).is_some()
    }

    /// Second line of a label.
    fn state(&self, i: usize, places: &Places) -> String {
        if let Some(why) = self.refusal(i, places) {
            return why.to_owned();
        }
        if let Some((_, key)) = self.fittings.pad_key(i) {
            return PAD[key].words.to_owned();
        }
        let c = self.control(i);
        match self.roles[i] {
            Role::Inert => "Not simulated".to_owned(),
            Role::Screen(side, number) => {
                let now = (places.weapon, places.armed);
                let key = (self.screens).key(&self.fittings.displays, side, number, now);
                key.map_or_else(
                    || "Not used on this page".to_owned(),
                    |key| screens::in_words(key, &self.screens, side),
                )
            }
            Role::Page(_, page) => format!("{} page", page.name()),
            Role::Tune(side, rocker) => {
                format!("{:.0}%", 100.0 * self.screens.tuned(side, rocker))
            }
            Role::CautionReset => "Press to reset, hold to test the lamps".to_owned(),
            Role::Flare => "Press to release one of each".to_owned(),
            Role::Weapon if c.spring_back => places.weapon.label().to_owned(),
            Role::Camera(rocker) => {
                format!("{:.0}%", 100.0 * self.screens.camera.tuned(rocker))
            }
            Role::Range => format!("{:.0} NM", RANGES_NM[self.screens.range(0)]),
            Role::Ground if places.weapon == HudMode::Bomb => "Bombs".to_owned(),
            Role::Ground => "Press for bombs, or the radar's map".to_owned(),
            Role::Panel(s) if unmarked(s, c).is_some() => sentence(s.stop_name(places.panel.at(s))),
            role if rests(c, role) != c.stops.len() => format!("{}%", 10 * self.stop(i, places)),
            _ => sentence(&c.stops[self.stop(i, places)].0),
        }
    }
}

/// "taxi" becomes "Taxi".
fn sentence(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn sound_of(kind: ControlKind) -> SwitchKind {
    match kind {
        ControlKind::Toggle | ControlKind::Lever => SwitchKind::Toggle,
        ControlKind::Guard => SwitchKind::Guard,
        ControlKind::Knob => SwitchKind::Knob,
        ControlKind::Button => SwitchKind::Button,
    }
}

/// Middle and half size of the up-front keys on the panel. Nothing for a jet
/// whose keys shine with the other marks.
fn key_pad(fittings: &Fittings, roles: &[Role]) -> [f32; 4] {
    if !roles.contains(&Role::Panel(Switch::LightKeys)) {
        return [0.0; 4];
    }
    let all = fittings.controls.iter().zip(&fittings.sites);
    let own = |id: &str| id.starts_with("ufc_") || id.starts_with("key_");
    let keys = all.filter(|(c, _)| c.kind == ControlKind::Button && own(&c.id));
    let at = keys.filter_map(|(_, site)| Some(site.as_ref()?.centre_m.truncate()));
    let far = (glam::Vec2::INFINITY, glam::Vec2::NEG_INFINITY);
    let (lo, hi) = at.fold(far, |(lo, hi), p| (lo.min(p), hi.max(p)));
    if lo.x > hi.x {
        return [0.0; 4];
    }
    let (middle, half) = (0.5 * (lo + hi), 0.5 * (hi - lo) + KEY_M);
    [middle.x, middle.y, half.x, half.y]
}

#[cfg(test)]
pub mod tests;
