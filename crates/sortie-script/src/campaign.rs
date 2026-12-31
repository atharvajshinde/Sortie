//! The campaign (`missions/campaign.ron`): missions flown in order.

use std::path::Path;

use serde::Deserialize;

use crate::desc::MissionEntry;
use crate::runtime::ScriptError;

/// One flight of the campaign.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CampaignFlight {
    /// Folder name of the mission.
    pub mission: String,
    /// Why it is flown, shown before the briefing.
    pub story: String,
}

/// Missions in a row, flown with a limited number of jets.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CampaignDesc {
    pub title: String,
    /// The rules in a few words.
    pub intro: String,
    /// Jets at the start. A lost one is not replaced.
    pub jets: u32,
    pub flights: Vec<CampaignFlight>,
    /// Closing words.
    pub won: String,
    pub lost: String,
}

impl CampaignDesc {
    /// Loads the campaign under `data_dir`; `None` if there is no file.
    /// Every flight must be one of `missions`.
    pub fn load(data_dir: &Path, missions: &[MissionEntry]) -> Result<Option<Self>, ScriptError> {
        let path = data_dir.join("missions/campaign.ron");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(ScriptError::Io { path, source }),
        };
        let bad = |message: String| ScriptError::Parse {
            path: path.clone(),
            message,
        };
        let c: Self = ron::from_str(&text).map_err(|e| bad(e.to_string()))?;
        if c.jets == 0 || c.flights.is_empty() {
            return Err(bad("a campaign needs jets and flights".to_owned()));
        }
        for f in &c.flights {
            if !missions.iter().any(|m| m.desc.id == f.mission) {
                return Err(bad(format!("no mission `{}`", f.mission)));
            }
        }
        Ok(Some(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desc::{MissionKind, discover_missions};

    /// Its flights over the coast of Norway.
    const NORDLAND: [&str; 2] = ["12_vestfjord_sweep", "13_coast_depot"];

    #[test]
    fn the_campaign_flies_every_fighter_mission_over_the_sierra_and_two_in_nordland() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let missions = discover_missions(&data).expect("missions");
        let c = CampaignDesc::load(&data, &missions)
            .expect("readable")
            .expect("shipped");
        let mut flown: Vec<_> = c.flights.iter().map(|f| f.mission.clone()).collect();
        flown.sort();
        let mut fights: Vec<_> = missions
            .iter()
            .filter(|m| m.desc.kind == MissionKind::Combat)
            // Three of Nordland's fights stand on their own, and so do flights
            // that bring their own jet.
            .filter(|m| m.desc.theatre != "nordland" || NORDLAND.contains(&m.desc.id.as_str()))
            .filter(|m| m.desc.aircraft.is_none())
            .map(|m| m.desc.id.clone())
            .collect();
        fights.sort();
        assert_eq!(flown, fights);
        assert!(CampaignDesc::load(&data, &[]).is_err(), "unknown mission");
        assert_eq!(
            CampaignDesc::load(Path::new("/nowhere"), &[]).expect("fine"),
            None
        );
    }
}
