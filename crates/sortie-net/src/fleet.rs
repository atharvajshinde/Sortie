//! The kinds of jet an online game knows, in the same order on every machine.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sortie_sim::SimError;
use sortie_sim::airframe::Airframe;

/// The jets one may fly online: folders under `data/aircraft`. The place in
/// this list is what goes over the network, so a change needs a new protocol
/// version. It is shorter than [`sortie_sim::aircraft::JETS`], all the jets of
/// the game: the XF-15, which only flies alone, is missing.
pub const ONLINE_JETS: [&str; 6] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas"];
/// Their short names, in the same order.
pub const JET_NAMES: [&str; 6] = ["F-16C", "F-15C", "F/A-18C", "F-22A", "F-35A", "Tejas"];
/// Bits for a place in [`ONLINE_JETS`].
pub(crate) const JET_BITS: u32 = 3;

/// The loaded jets. There is always at least one.
#[derive(Debug, Clone)]
pub struct Fleet {
    first: Arc<Airframe>,
    more: Vec<Arc<Airframe>>,
}

impl Fleet {
    /// Loads all of [`ONLINE_JETS`].
    pub fn load(data: &Path) -> Result<Self, SimError> {
        let load = |id: &str| Airframe::load(&data.join("aircraft").join(id)).map(Arc::new);
        let [first, more @ ..] = ONLINE_JETS;
        Ok(Self {
            first: load(first)?,
            more: more.into_iter().map(load).collect::<Result<_, _>>()?,
        })
    }

    /// How many there are.
    pub(crate) fn count(&self) -> u8 {
        1 + self.more.len() as u8
    }

    /// The jet at this place, or the first if there is none.
    pub fn get(&self, jet: u8) -> &Arc<Airframe> {
        let more = usize::from(jet).checked_sub(1);
        more.and_then(|i| self.more.get(i)).unwrap_or(&self.first)
    }

    /// Whether a pilot may have the jet at this place with this loadout.
    pub(crate) fn allows(&self, jet: u8, loadout: u8) -> bool {
        let kind = self.get(jet);
        jet < self.count() && !kind.spec.flies_alone() && kind.has_loadout(loadout)
    }

    /// The place of the jet with this name, if one may fly it online.
    pub fn place_of(&self, id: &str) -> Option<u8> {
        (0..self.count()).find(|i| {
            let spec = &self.get(*i).spec;
            spec.id == id && !spec.flies_alone()
        })
    }
}

impl<A: Into<Arc<Airframe>>> From<A> for Fleet {
    fn from(only: A) -> Self {
        Self {
            first: only.into(),
            more: Vec::new(),
        }
    }
}

/// The files that decide how the jets fly.
pub(crate) fn files(data: &Path) -> impl Iterator<Item = PathBuf> {
    let aircraft = data.join("aircraft");
    ONLINE_JETS.into_iter().flat_map(move |id| {
        let dir = aircraft.join(id);
        ["aircraft.ron", "stores.ron", "systems.ron"].map(|f| dir.join(f))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_sim::aircraft::JETS;

    #[test]
    fn every_jet_is_online_but_those_that_fly_alone() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let load = |id: &str| Airframe::load(&data.join("aircraft").join(id)).expect("jet");
        let allowed: Vec<&str> = JETS
            .into_iter()
            .filter(|id| !load(id).spec.flies_alone())
            .collect();
        assert_eq!(allowed, ONLINE_JETS);
        assert_eq!(ONLINE_JETS.len(), JET_NAMES.len());
        let fleet = Fleet::load(&data).expect("fleet");
        assert_eq!(fleet.place_of("f22a"), Some(3));
        assert_eq!(fleet.place_of("xf15"), None);
        // Not even by a server that was given the jet itself.
        let only = Fleet::from(load("xf15"));
        assert_eq!(only.place_of("xf15"), None);
        assert!(!only.allows(0, 0));
        assert!(!files(&data).any(|f| f.starts_with(data.join("aircraft/xf15"))));
    }
}
