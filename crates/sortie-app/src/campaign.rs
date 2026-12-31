//! How far the player is in the campaign, saved in `campaign.ron`.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sortie_script::CampaignDesc;

use crate::logbook::{Entry, Outcome};
use crate::store;

const FILE: &str = "campaign.ron";

/// What has happened so far. The default is a campaign that has not begun.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// Flights completed, which is also the number of the next one.
    pub done: usize,
    pub jets_lost: u32,
    pub kills: u32,
}

/// Where the campaign stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// This flight is next, by number in the campaign.
    Next(usize),
    Won,
    Lost,
}

impl Progress {
    pub fn load(config_dir: &Path) -> Self {
        store::load(&config_dir.join(FILE))
    }

    pub fn save(&self, config_dir: &Path) {
        store::save(&config_dir.join(FILE), self);
    }

    pub fn jets_left(&self, c: &CampaignDesc) -> u32 {
        c.jets.saturating_sub(self.jets_lost)
    }

    pub fn standing(&self, c: &CampaignDesc) -> Standing {
        // Whoever wins the last flight with the last jet has won.
        if self.done >= c.flights.len() {
            Standing::Won
        } else if self.jets_left(c) == 0 {
            Standing::Lost
        } else {
            Standing::Next(self.done)
        }
    }

    /// Counts a flight that has ended.
    pub fn add(&mut self, c: &CampaignDesc, flight: &Entry) {
        if !matches!(self.standing(c), Standing::Next(_)) {
            return;
        }
        self.kills += flight.kills;
        self.jets_lost += u32::from(flight.aircraft_lost);
        self.done += usize::from(flight.outcome == Outcome::Completed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_script::CampaignFlight;

    fn campaign() -> CampaignDesc {
        let flight = |m: &str| CampaignFlight {
            mission: m.to_owned(),
            story: String::new(),
        };
        CampaignDesc {
            title: String::new(),
            intro: String::new(),
            jets: 2,
            flights: vec![flight("a"), flight("b")],
            won: String::new(),
            lost: String::new(),
        }
    }

    fn flight(outcome: Outcome, aircraft_lost: bool) -> Entry {
        Entry {
            outcome,
            aircraft_lost,
            kills: 1,
            ..Entry::default()
        }
    }

    #[test]
    fn a_failed_flight_is_flown_again_and_a_lost_jet_is_gone() {
        let c = campaign();
        let mut p = Progress::default();
        p.add(&c, &flight(Outcome::Failed, false));
        assert_eq!((p.standing(&c), p.jets_left(&c)), (Standing::Next(0), 2));
        p.add(&c, &flight(Outcome::Completed, true));
        assert_eq!((p.standing(&c), p.jets_left(&c)), (Standing::Next(1), 1));
        p.add(&c, &flight(Outcome::Ended, true));
        assert_eq!(p.standing(&c), Standing::Lost);
        let over = p.clone();
        p.add(&c, &flight(Outcome::Completed, false));
        assert_eq!(p, over, "a lost campaign stays lost");
    }

    #[test]
    fn the_last_flight_wins_even_with_the_last_jet() {
        let c = campaign();
        let mut p = Progress {
            done: 1,
            jets_lost: 1,
            kills: 0,
        };
        p.add(&c, &flight(Outcome::Completed, true));
        assert_eq!(p.standing(&c), Standing::Won);
        assert_eq!(p.kills, 1);
    }

    #[test]
    fn progress_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("sortie-campaign-{}", std::process::id()));
        let p = Progress {
            done: 3,
            jets_lost: 1,
            kills: 4,
        };
        p.save(&dir);
        assert_eq!(Progress::load(&dir), p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_and_legacy_campaign_progress_loads_cleanly() {
        let dir =
            std::env::temp_dir().join(format!("sortie-campaign-compat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join(FILE), "(done: 2, unknown_legacy: true)").expect("write");
        let p = Progress::load(&dir);
        assert!(!dir.join("campaign.ron.bad").exists());
        assert_eq!(
            p,
            Progress {
                done: 2,
                jets_lost: 0,
                kills: 0,
            }
        );

        std::fs::write(dir.join(FILE), "()").expect("write empty");
        assert_eq!(Progress::load(&dir), Progress::default());
        assert!(!dir.join("campaign.ron.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
