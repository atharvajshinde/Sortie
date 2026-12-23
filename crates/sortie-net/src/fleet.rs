//! The kinds of jet an online game knows, in the same order on every machine.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sortie_sim::SimError;
use sortie_sim::airframe::Airframe;

/// Folders under `data/aircraft`. The place in this list is what goes over
/// the network, so a change needs a new protocol version.
pub const JETS: [&str; 5] = ["f16c", "f15c", "fa18c", "f22a", "f35a"];
/// Their short names, in the same order.
pub const JET_NAMES: [&str; 5] = ["F-16C", "F-15C", "F/A-18C", "F-22A", "F-35A"];
/// Bits for a place in [`JETS`].
pub(crate) const JET_BITS: u32 = 3;

/// The loaded jets. There is always at least one.
#[derive(Debug, Clone)]
pub struct Fleet {
    first: Arc<Airframe>,
    more: Vec<Arc<Airframe>>,
}

impl Fleet {
    /// Loads all of [`JETS`].
    pub fn load(data: &Path) -> Result<Self, SimError> {
        let load = |id: &str| Airframe::load(&data.join("aircraft").join(id)).map(Arc::new);
        let [first, more @ ..] = JETS;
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

    /// The place of the jet with this name, or the first.
    pub fn place_of(&self, id: &str) -> u8 {
        (0..self.count())
            .find(|i| self.get(*i).spec.id == id)
            .unwrap_or(0)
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
    JETS.into_iter().flat_map(move |id| {
        let dir = aircraft.join(id);
        [dir.join("aircraft.ron"), dir.join("stores.ron")]
    })
}
