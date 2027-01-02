//! The pilot's side of the stores: when a bomb may go, what is said about it,
//! and what the page of the weapons shows.

use glam::DVec3;
use sortie_render::avionics::{MOST_STATIONS, StationMark, StoresReadout, TextLine};
use sortie_sim::SIM_DT_S;
use sortie_sim::combat::CombatTickEvents;
use sortie_sim::frames::render_to_ned_pos;
use sortie_sim::stores::{MissileMake, StoreKind, StoresState};
use sortie_sim::systems::{BOMB_COUNT, BOMB_SPACING_M, Refusal, Switch, station};
use sortie_terrain::Terrain;

use super::{FlightSession, panel};

/// The computer looks this far from its mark for a target, m (estimated).
const FINDS_M: f64 = 4_000.0;
/// And lets go if the bomb would then fall no farther beside it, m.
const BESIDE_M: f64 = 150.0;

impl FlightSession {
    /// What hangs on the player's jet.
    pub(super) fn stores(&self) -> &StoresState {
        &self.world.player().stores
    }

    /// The target on the ground nearest to where a bomb would fall now, NED:
    /// what the laser marks comes first.
    fn target_near(&self, mark: DVec3, terrain: &Terrain) -> Option<DVec3> {
        if let Some(at) = self.marked_spot(terrain) {
            return Some(render_to_ned_pos(at));
        }
        let far = |p: &DVec3| p.truncate().distance(mark.truncate());
        (self.ground_objects().into_iter())
            .map(|(_, at)| render_to_ned_pos(at))
            .filter(|p| far(p) < FINDS_M)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Drops a bomb, or leaves the moment to the computer, with clear feedback
    /// when neither can be.
    pub(super) fn try_drop_bomb(&mut self, terrain: &Terrain) {
        if self.stores().count(StoreKind::Mk82) == 0 {
            self.set_note("NO BOMBS LEFT", panel::NOTE_S, true);
            return;
        }
        if self.world.player().state.gear.weight_on_wheels {
            self.set_note("CANNOT DROP ON GROUND", panel::NOTE_S, true);
            return;
        }
        if self.stores_spec.bays.is_some() && self.inputs.panel.on(Switch::BayMain) {
            self.set_note("BAY DOORS SHUT", panel::NOTE_S, true);
            return;
        }
        if !self.inputs.panel.on(Switch::BombRelease) {
            self.pending_drop_bomb = true;
            self.set_note("BOMB AWAY", panel::NOTE_S, false);
            return;
        }
        if self.bomb_target.take().is_some() {
            self.set_note("RELEASE CANCELLED", panel::NOTE_S, false);
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let mark = self.bomb_impact(&self.world.player().state, &ground);
        self.bomb_target = mark.and_then(|m| self.target_near(m, terrain));
        let (text, wrong) = match self.bomb_target {
            Some(_) => ("COMPUTER RELEASE", false),
            None => ("NO TARGET ON THE GROUND", true),
        };
        self.set_note(text, panel::NOTE_S, wrong);
    }

    /// Metres that the first bomb falls short, so that the middle of all that
    /// leave for one press meets the target.
    fn half_stick_m(&self) -> f64 {
        let place = |s| usize::from(self.inputs.panel.at(s));
        let count = BOMB_COUNT[place(Switch::BombCount).min(BOMB_COUNT.len() - 1)];
        let apart = BOMB_SPACING_M[place(Switch::BombSpacing).min(BOMB_SPACING_M.len() - 1)];
        0.5 * apart * f64::from(count - 1)
    }

    /// Asks for a bomb as the mark passes the target that the computer aims at.
    fn step_computer(&mut self, ground: &impl Fn(f64, f64) -> f64) {
        let Some(target) = self.bomb_target else {
            return;
        };
        let st = &self.world.player().state;
        let along = st.vel_ned_mps.with_z(0.0).normalize_or(DVec3::X);
        let one_tick_m = st.vel_ned_mps.length() * SIM_DT_S;
        let mark = self.bomb_impact(st, ground);
        let Some(mark) = mark.filter(|_| self.may_drop()) else {
            self.bomb_target = None;
            return;
        };
        let to = (target - mark).with_z(0.0);
        let ahead = to.dot(along) - self.half_stick_m();
        // The mark moves on between two ticks.
        if ahead > 0.5 * one_tick_m {
            return;
        }
        self.bomb_target = None;
        if to.reject_from(along).length() < BESIDE_M && ahead > -BESIDE_M {
            self.pending_drop_bomb = true;
            self.set_note("BOMB AWAY", panel::NOTE_S, false);
        } else {
            self.set_note("TARGET MISSED: NO RELEASE", panel::NOTE_S, true);
        }
    }

    fn may_drop(&self) -> bool {
        let player = self.world.player();
        self.master_arm
            && player.armament.powered
            && player.is_alive()
            && !player.state.gear.weight_on_wheels
    }

    /// Where the next bomb hangs, if one was asked for and may leave.
    pub(super) fn next_bomb(&mut self, ground: &impl Fn(f64, f64) -> f64) -> Option<DVec3> {
        self.step_computer(ground);
        let wanted = std::mem::take(&mut self.pending_drop_bomb);
        let hung = self.stores().slots().iter();
        let mut hung = hung.filter(|s| s.loaded && s.kind == StoreKind::Mk82);
        let slot = hung.next().filter(|_| wanted && self.may_drop());
        slot.map(|s| s.pos_body_m)
    }

    /// The note with the name of the jet's own missile.
    pub(super) fn say(&self, american: &'static str, indian: &'static str) -> &'static str {
        match self.stores_spec.missiles {
            MissileMake::American => american,
            MissileMake::Indian => indian,
        }
    }

    /// Why an AIM-9 or an AIM-120 cannot leave yet.
    pub(super) fn missile_waits(&self, kind: StoreKind) -> Option<&'static str> {
        let player = self.world.player();
        let main = kind == StoreKind::Aim120c;
        let side = (self.stores_spec.bays.as_ref())
            .is_some_and(|b| !main && b.pair == sortie_sim::bays::Bay::Side);
        let doors = if side {
            Switch::BaySide
        } else {
            Switch::BayMain
        };
        if self.stores_spec.bays.is_some() && self.inputs.panel.on(doors) {
            Some("BAY DOORS SHUT")
        } else if main && player.armament.warmed < 1.0 {
            Some(self.say("AIM-120 WARMING UP", "DERBY WARMING UP"))
        } else if !main && !player.armament.seeker_is_cold() {
            Some(self.say("AIM-9 SEEKER COOLING", "R-73 SEEKER COOLING"))
        } else if self.stores().next(kind, false).is_none() && self.stores().count(kind) > 0 {
            Some("MISSILE HUNG: JETTISON IT")
        } else {
            None
        }
    }

    /// Says what left, or why nothing did.
    pub(super) fn tell_stores(&mut self, ev: &CombatTickEvents) {
        if ev.player_jettisoned > 0 {
            self.set_note("STORES JETTISONED", panel::NOTE_S, false);
        }
        let Some(why) = ev.player_refused else { return };
        let text = match why {
            Refusal::NoPower => "NO JETTISON: NO POWER",
            Refusal::OnWheels => "NO JETTISON ON THE GROUND",
            Refusal::Safe => "NO JETTISON: MASTER ARM SAFE",
            Refusal::NothingChosen => "NO JETTISON: NOTHING SELECTED",
            Refusal::DoorsShut => "NO JETTISON: BAY DOORS SHUT",
            Refusal::Hung => "STORE HUNG: SECOND RELEASE OR JETTISON",
        };
        self.set_note(text, panel::NOTE_S, true);
    }

    /// Stations, readiness and the settings of the bombs for the page.
    pub(super) fn fill_stores(&self, r: &mut StoresReadout) {
        let player = self.world.player();
        let (arm, panel) = (&player.armament, &self.inputs.panel);
        let load = panel.at(Switch::JettisonLoad);
        let chosen = |kind: StoreKind| match load {
            1 => kind.is_tank(),
            2 => kind == StoreKind::Mk82,
            3 => kind == StoreKind::Aim120c,
            4 => kind == StoreKind::Aim9m,
            _ => false,
        };
        let slots = player.stores.slots();
        r.stations = std::array::from_fn::<_, MOST_STATIONS, _>(|i| {
            slots.get(i).map(|s| StationMark {
                lateral_m: s.pos_body_m.y as f32,
                kind: s.kind,
                loaded: s.loaded,
                hung: s.hung,
                chosen: chosen(s.kind) || station(s).is_some_and(|at| arm.stations[at]),
            })
        });
        r.powered = arm.powered;
        r.cooled = arm.cooled as f32;
        r.warmed = arm.warmed as f32;
        let name = |s: Switch| s.stop_name(panel.at(s));
        r.jettison = TextLine::new(match load {
            0 => "",
            _ => name(Switch::JettisonLoad),
        });
        r.bomb_lines = [
            TextLine::new(&format!("{} BOMB", name(Switch::BombCount))),
            TextLine::new(name(Switch::BombSpacing)),
            TextLine::new(&format!("FUSE {}", name(Switch::BombFuse))),
            TextLine::new(match self.bomb_target {
                Some(_) => "AIMING",
                None => name(Switch::BombRelease),
            }),
        ];
        r.doors_shut = self.stores_spec.bays.is_some()
            && (panel.on(Switch::BayMain) || panel.on(Switch::BaySide));
    }
}

#[cfg(test)]
mod tests {
    use sortie_render::avionics::AvionicsState;
    use sortie_render::hud::HudMode;
    use sortie_sim::ground::{GroundTarget, GroundTargetKind};

    use super::super::sensors::tests::{click, flying, push_key, step};
    use super::*;
    use crate::cockpit::Role;

    const ARMED: [&str; 6] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas"];

    /// A jet in the air with this loadout, the weapons live.
    fn armed(jet: &str, loadout: usize) -> (Terrain, FlightSession) {
        let (terrain, mut s) = flying(jet);
        assert!(s.world.player_mut().equip_loadout(loadout));
        s.master_arm = true;
        (terrain, s)
    }

    fn loaded(s: &FlightSession) -> usize {
        s.stores().slots().iter().filter(|s| s.loaded).count()
    }

    fn note(s: &FlightSession) -> Option<&'static str> {
        s.note.map(|n| n.0)
    }

    #[test]
    fn the_emergency_button_of_every_jet_clears_it() {
        for jet in ARMED {
            let (terrain, mut s) = armed(jet, 3);
            assert!(loaded(&s) > 2, "{jet}");
            click(&mut s, Role::Panel(Switch::JettisonEmergency));
            step(&mut s, &terrain, 150);
            assert_eq!(loaded(&s), 2, "{jet}");
            assert_eq!(note(&s), Some("STORES JETTISONED"), "{jet}");
        }
    }

    #[test]
    fn bombs_alone_leave_every_jet_by_its_own_controls() {
        for jet in ARMED {
            let (terrain, mut s) = armed(jet, 3);
            let before = loaded(&s);
            s.cockpit
                .open_page(0, sortie_assets::displays::DisplayPage::Stores);
            if jet == "f35a" {
                // The sixth menu has the keys for the bombs, the next this one.
                s.inputs.panel.set(Switch::JettisonLoad, 2);
            } else {
                for _ in 0..2 {
                    push_key(&mut s, "JLD");
                }
            }
            let mut r = StoresReadout::default();
            s.fill_stores(&mut r);
            let chosen = r.stations.iter().flatten().filter(|m| m.chosen);
            assert!(chosen.clone().all(|m| m.kind == StoreKind::Mk82));
            assert_eq!((chosen.count(), r.jettison.as_str()), (2, "bombs"));
            if s.cockpit.has_switch(Switch::JettisonSelect) {
                click(&mut s, Role::Panel(Switch::JettisonSelect));
            } else {
                push_key(&mut s, "JETT");
            }
            step(&mut s, &terrain, 150);
            assert_eq!(s.stores().count(StoreKind::Mk82), 0, "{jet}");
            assert_eq!(loaded(&s), before - 2, "{jet}");
        }
    }

    #[test]
    fn the_computer_lets_go_as_the_mark_meets_the_target() {
        let (terrain, mut s) = armed("f16c", 3);
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        s.hud_mode = HudMode::Bomb;
        s.inputs.panel.set(Switch::BombRelease, 1);
        s.world.ground_targets.clear();
        s.try_drop_bomb(&terrain);
        assert_eq!(note(&s), Some("NO TARGET ON THE GROUND"));
        let st = s.world.player().state;
        let mark = s.bomb_impact(&st, &ground).expect("a mark");
        let mut at = mark + st.vel_ned_mps.with_z(0.0).normalize() * 700.0;
        at.z = -terrain.height_at(at.y, -at.x);
        let truck = GroundTarget::new(GroundTargetKind::Truck, at, 0.0);
        s.world.ground_targets.push(truck);
        s.try_drop_bomb(&terrain);
        assert_eq!(note(&s), Some("COMPUTER RELEASE"));
        step(&mut s, &terrain, 60);
        assert_eq!(s.world.bombs.len(), 0, "not yet");
        let mut frames = 60;
        while s.world.bombs.is_empty() {
            step(&mut s, &terrain, 1);
            frames += 1;
            assert!(frames < 600, "it never let go");
        }
        let mut miss_m = None;
        for _ in 0..2_400 {
            step(&mut s, &terrain, 1);
            miss_m = miss_m.or(s.frame_events.bomb_results.first().and_then(|r| r.miss_m));
        }
        assert!(miss_m.expect("landed") < 25.0, "{miss_m:?}");
        // The second press takes the order back.
        s.world.ground_targets[0].health = 1.0;
        s.bomb_target = Some(at);
        s.try_drop_bomb(&terrain);
        assert_eq!((s.bomb_target, note(&s)), (None, Some("RELEASE CANCELLED")));
    }

    #[test]
    fn what_is_not_ready_says_so() {
        let (terrain, mut s) = armed("f22a", 2);
        assert_eq!(s.missile_waits(StoreKind::Aim9m), None);
        assert_eq!(s.missile_waits(StoreKind::Aim120c), None);
        click(&mut s, Role::Panel(Switch::BaySide));
        assert_eq!(s.missile_waits(StoreKind::Aim9m), Some("BAY DOORS SHUT"));
        assert_eq!(s.missile_waits(StoreKind::Aim120c), None);
        click(&mut s, Role::Panel(Switch::BayMain));
        assert_eq!(s.missile_waits(StoreKind::Aim120c), Some("BAY DOORS SHUT"));
        s.inputs.panel.turn(Switch::BaySide, false);
        s.inputs.panel.turn(Switch::BayMain, false);
        let arm = &mut s.world.player_mut().armament;
        (arm.cooled, arm.warmed) = (0.5, 0.5);
        assert_eq!(
            s.missile_waits(StoreKind::Aim9m),
            Some("AIM-9 SEEKER COOLING")
        );
        assert_eq!(
            s.missile_waits(StoreKind::Aim120c),
            Some("AIM-120 WARMING UP")
        );
        step(&mut s, &terrain, 700);
        assert_eq!(s.missile_waits(StoreKind::Aim9m), None);
        assert_eq!(s.missile_waits(StoreKind::Aim120c), None);
    }

    #[test]
    fn the_second_button_of_the_f16_drops_a_bomb_that_hangs() {
        let (terrain, mut s) = armed("f16c", 3);
        s.hud_mode = HudMode::Bomb;
        for _ in 0..2 {
            let stores = &mut s.world.player_mut().stores;
            let i = stores.next(StoreKind::Mk82, false).expect("a bomb");
            stores.hang(i);
        }
        s.try_drop_bomb(&terrain);
        step(&mut s, &terrain, 5);
        assert_eq!(s.stores().count(StoreKind::Mk82), 2);
        assert!(note(&s).is_some_and(|n| n.starts_with("STORE HUNG")));
        click(&mut s, Role::Panel(Switch::AlternateRelease));
        step(&mut s, &terrain, 5);
        assert_eq!(s.stores().count(StoreKind::Mk82), 1);
    }

    #[test]
    fn the_readout_is_part_of_the_page() {
        let (terrain, s) = armed("fa18c", 4);
        let mut a = AvionicsState::default();
        s.fill_stores(&mut a.stores);
        let marks: Vec<_> = a.stores.stations.iter().flatten().collect();
        assert_eq!(marks.len(), s.stores().slots().len());
        assert!(marks.iter().any(|m| m.kind.is_tank() && m.lateral_m == 0.0));
        assert_eq!(a.stores.bomb_lines[1].as_str(), "10 m");
        drop(terrain);
    }
}
