//! Who wears which livery, and keeping just those pictures on the GPU.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use sortie_assets::liveries::{AGGRESSOR, STANDARD};
use sortie_assets::{AssetError, Liveries, Livery};
use sortie_render::Renderer;
use sortie_render::livery::{LiveryNumbers, LiveryPicture};

use crate::jets::{JETS, aircraft_asset_tier};

/// Most pictures decoded at the same time.
const WORKERS: usize = 4;

/// A kind of jet and the livery on it.
pub type Dress = (String, String);

/// What the jets of one flight wear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Squad {
    /// Livery of the player's jet.
    pub player: String,
    /// Livery of the others in the squadron, parked jets included.
    pub wingmen: String,
    /// Liveries of the other pilots of an online game, by aircraft.
    pub online: Option<BTreeMap<u32, String>>,
    /// Where the renderer has them.
    pub numbers: LiveryNumbers,
}

impl Default for Squad {
    fn default() -> Self {
        Self {
            player: STANDARD.to_owned(),
            wingmen: STANDARD.to_owned(),
            online: None,
            numbers: LiveryNumbers::default(),
        }
    }
}

impl Squad {
    /// The livery of an AI or online aircraft. `named` is what the mission
    /// says.
    pub fn other<'a>(&'a self, id: u32, friendly: bool, named: Option<&'a str>) -> &'a str {
        match &self.online {
            Some(online) => online.get(&id).map_or(STANDARD, String::as_str),
            None => named.unwrap_or(if friendly { &self.wingmen } else { AGGRESSOR }),
        }
    }
}

struct Painted {
    dress: Dress,
    roughness: f32,
    picture: Result<Option<LiveryPicture>, AssetError>,
}

/// The liveries of every jet, and the pictures on their way to the GPU.
pub struct Wardrobe {
    data_dir: PathBuf,
    jets: BTreeMap<String, Liveries>,
    /// For a jet that is not in `jets`.
    plain: Liveries,
    wanted: BTreeSet<Dress>,
    /// Being decoded on other threads.
    coming: BTreeSet<Dress>,
    /// Those that cannot be shown; the jets wear the standard paint.
    given_up: BTreeSet<Dress>,
    door: (Sender<Painted>, Receiver<Painted>),
}

impl Wardrobe {
    pub fn load(data_dir: &Path) -> Result<Self, AssetError> {
        let load = |id: &str| {
            let table = Liveries::load(&data_dir.join("aircraft").join(id))?;
            Ok((id.to_owned(), table))
        };
        Ok(Self {
            data_dir: data_dir.to_owned(),
            jets: JETS.iter().map(|id| load(id)).collect::<Result<_, _>>()?,
            plain: Liveries::default(),
            wanted: BTreeSet::new(),
            coming: BTreeSet::new(),
            given_up: BTreeSet::new(),
            door: channel(),
        })
    }

    /// The liveries of a jet.
    pub fn of(&self, jet: &str) -> &Liveries {
        self.jets.get(jet).unwrap_or(&self.plain)
    }

    /// `livery` if the jet has it, otherwise the standard one.
    pub fn known<'a>(&self, jet: &str, livery: &'a str) -> &'a str {
        self.of(jet).find(livery).map_or(STANDARD, |_| livery)
    }

    /// What a flight wears whose leader flies `jet` in `livery`.
    pub fn squad(&self, jet: &str, livery: &str) -> Squad {
        let player = self.known(jet, livery);
        let wingmen = self.of(jet).wingmen_of(player);
        Squad {
            player: player.to_owned(),
            wingmen: wingmen.to_owned(),
            ..Squad::default()
        }
    }

    fn painted(&self, (jet, livery): &Dress) -> Option<&Livery> {
        let found = self.of(jet).find(livery)?;
        found.picture.is_some().then_some(found)
    }

    /// Says which liveries are needed. Unknown ones and `standard` need
    /// nothing. The missing pictures are decoded on other threads.
    pub fn want(&mut self, dresses: impl IntoIterator<Item = Dress>, renderer: &Renderer) {
        let mut wanted: BTreeSet<Dress> = dresses.into_iter().collect();
        wanted.retain(|d| self.painted(d).is_some());
        if wanted != self.wanted {
            self.given_up.clear();
            self.wanted = wanted;
        }
        let numbers = renderer.livery_numbers();
        let missing: Vec<Dress> = self
            .wanted
            .iter()
            .filter(|d| !self.coming.contains(*d) && !self.given_up.contains(*d))
            .filter(|(jet, livery)| numbers.of(jet, livery) == 0)
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let tier = aircraft_asset_tier(renderer.tier());
        let format = renderer.livery_format();
        for part in missing.chunks(missing.len().div_ceil(WORKERS)) {
            let mut work = Vec::new();
            for dress in part {
                if let Some(livery) = self.painted(dress).cloned() {
                    let dir = self.data_dir.join("aircraft").join(&dress.0);
                    work.push((dress.clone(), livery, dir));
                    self.coming.insert(dress.clone());
                }
            }
            let out = self.door.0.clone();
            thread::spawn(move || {
                for (dress, livery, dir) in work {
                    let picture = livery.load_picture(&dir, tier);
                    let done = Painted {
                        dress,
                        roughness: livery.roughness,
                        picture: picture.map(|p| p.map(|i| LiveryPicture::new(i, format))),
                    };
                    if out.send(done).is_err() {
                        return;
                    }
                }
            });
        }
    }

    /// Forgets what is not wanted.
    fn tidy(&self, renderer: &mut Renderer) {
        renderer.keep_liveries(|jet, id| self.wanted.iter().any(|(j, l)| j == jet && l == id));
    }

    fn hang(&mut self, p: Painted, renderer: &mut Renderer) {
        self.coming.remove(&p.dress);
        if !self.wanted.contains(&p.dress) {
            return;
        }
        let (jet, livery) = &p.dress;
        match p.picture {
            Ok(Some(picture)) => {
                tracing::info!("livery `{livery}` of {jet}");
                if let Err(e) = renderer.add_livery(jet, livery, &picture, p.roughness) {
                    tracing::warn!("livery `{livery}` of {jet}: {e}");
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("livery `{livery}` of {jet}: {e}"),
        }
        if renderer.livery_numbers().of(jet, livery) == 0 {
            self.given_up.insert(p.dress);
        }
    }

    /// Takes in at most one picture that is ready. Call every frame.
    pub fn poll(&mut self, renderer: &mut Renderer) {
        self.tidy(renderer);
        if let Ok(p) = self.door.1.try_recv() {
            self.hang(p, renderer);
        }
    }

    /// Nothing that is wanted is still on its way.
    pub fn is_settled(&self) -> bool {
        self.coming.is_disjoint(&self.wanted)
    }

    /// Waits for everything that is wanted, for when nobody is watching.
    pub fn settle(&mut self, renderer: &mut Renderer) {
        self.tidy(renderer);
        while !self.is_settled() {
            // The sender in `door` keeps the channel open.
            let Ok(p) = self.door.1.recv() else { return };
            self.hang(p, renderer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wardrobe() -> Wardrobe {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        Wardrobe::load(&data).expect("liveries")
    }

    #[test]
    fn wingmen_match_the_player_and_enemies_are_aggressors() {
        let s = wardrobe().squad("f16c", "black");
        assert_eq!((&*s.player, &*s.wingmen), ("black", "black"));
        assert_eq!(s.other(7, true, None), "black");
        assert_eq!(s.other(7, false, None), AGGRESSOR);
        assert_eq!(s.other(7, false, Some("display")), "display");
        // One leader is enough.
        let s = wardrobe().squad("fa18c", "leader");
        assert_eq!((&*s.player, &*s.wingmen), ("leader", STANDARD));
    }

    #[test]
    fn an_unknown_livery_is_the_standard_one() {
        let s = wardrobe().squad("f15c", "pink");
        assert_eq!((&*s.player, &*s.wingmen), (STANDARD, STANDARD));
        assert_eq!(wardrobe().known("mig29", "black"), STANDARD);
    }

    #[test]
    fn online_everybody_wears_what_the_server_says() {
        let s = Squad {
            online: Some(BTreeMap::from([(1_003, "leader".to_owned())])),
            ..wardrobe().squad("f16c", "black")
        };
        assert_eq!(s.other(1_003, false, None), "leader");
        assert_eq!(s.other(1_004, true, None), STANDARD);
    }
}
