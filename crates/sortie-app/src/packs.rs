//! Packs with finer ground: which there are, where they lie, and
//! putting a downloaded one in its place (D-860). The game never needs one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sortie_terrain::pack::{EXTENSION, Pack, PackError};

/// A pack that is made for this game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    /// Folder name of its map.
    pub map: &'static str,
    pub title: &'static str,
    /// File to download.
    pub file: &'static str,
    /// Its size, bytes.
    pub size_bytes: u64,
    /// What it adds.
    pub about: &'static str,
    /// Places to compare without and with it.
    pub views: &'static [View],
}

/// A place on a map, seen without and with its pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub title: &'static str,
    /// Its files in `data/pictures/` start with this.
    pub name: &'static str,
}

impl View {
    /// The pictures without and with the pack.
    pub fn pair(&self) -> [String; 2] {
        ["without", "with"].map(|w| format!("{}_{w}", self.name))
    }
}

pub const OFFERS: [Offer; 2] = [
    Offer {
        map: "nordland",
        title: "HD Terrain: Nordland",
        file: "hd-terrain-nordland.sortiepack",
        size_bytes: 101_036_150,
        about: "The measured shape of the coast around Bodø every 2.5 to 5 m, and its real buildings. It has no aerial photographs.",
        views: &[
            View {
                title: "The harbour of Bodø",
                name: "pack_nordland_harbour",
            },
            View {
                title: "Houses east of Bodø",
                name: "pack_nordland_houses",
            },
        ],
    },
    Offer {
        map: "sierra",
        title: "HD Terrain: Sierra",
        file: "hd-terrain-sierra.sortiepack",
        size_bytes: 883_360_771,
        about: "The measured shape of the Owens Valley and the Sierra crest every 2.5 to 5 m, aerial photographs with 1.25 to 2.5 m to the pixel, and the real buildings.",
        views: &[
            View {
                title: "Lone Pine",
                name: "pack_sierra_town",
            },
            View {
                title: "The Alabama Hills",
                name: "pack_sierra_hills",
            },
            View {
                title: "Mount Whitney",
                name: "pack_sierra_crest",
            },
        ],
    },
];

/// A pack file that was found.
#[derive(Debug, Clone)]
pub struct Installed {
    pub path: PathBuf,
    /// The open pack, or why it cannot be used.
    pub pack: Result<Arc<Pack>, String>,
}

impl Installed {
    /// Whether this is the pack for `map`; a damaged file goes by its name.
    pub fn is_for(&self, map: &str) -> bool {
        match &self.pack {
            Ok(p) => p.info().map == map,
            Err(_) => OFFERS
                .iter()
                .any(|o| o.map == map && self.path.file_name().is_some_and(|n| n == o.file)),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(transparent)]
    Pack(#[from] PackError),
    #[error("cannot copy the pack to {path}: {source}")]
    Copy {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// The player's own folder for packs.
pub fn folder(config_dir: &Path) -> PathBuf {
    config_dir.join("packs")
}

/// Every pack in the player's folder and beside the game's own data, those
/// that can be used first and newest first.
pub fn list(data_dir: &Path, config_dir: &Path) -> Vec<Installed> {
    let mut found: Vec<Installed> = [folder(config_dir), data_dir.join("packs")]
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == EXTENSION))
        .map(|path| {
            let pack = Pack::open(&path).map(Arc::new).map_err(|e| {
                tracing::warn!("{e}");
                e.to_string()
            });
            Installed { path, pack }
        })
        .collect();
    let rank = |i: &Installed| match &i.pack {
        Ok(p) => (0, u32::MAX - p.info().edition),
        Err(_) => (1, 0),
    };
    found.sort_by_key(rank);
    found
}

/// The pack to use for `map`.
pub fn find(packs: &[Installed], map: &str) -> Option<Arc<Pack>> {
    packs
        .iter()
        .filter_map(|i| i.pack.as_ref().ok())
        .find(|p| p.info().map == map)
        .cloned()
}

/// Copies a downloaded pack to the player's folder and checks every part of
/// the copy. A file that fails leaves what was installed before untouched.
pub fn install(
    file: &Path,
    config_dir: &Path,
    progress: impl FnMut(f32),
) -> Result<Installed, InstallError> {
    let new = Pack::open(file)?;
    let dir = folder(config_dir);
    let offer = OFFERS.iter().find(|o| o.map == new.info().map);
    let name = offer.map_or_else(
        || format!("{}.{EXTENSION}", file_stem(&new.info().map)),
        |o| o.file.to_owned(),
    );
    drop(new);
    let to = dir.join(name);
    let copy_error = |path: &Path| {
        let path = path.to_path_buf();
        move |source| InstallError::Copy { path, source }
    };
    std::fs::create_dir_all(&dir).map_err(copy_error(&dir))?;
    let same = std::fs::canonicalize(file).ok() == std::fs::canonicalize(&to).ok() && to.exists();
    if same {
        Pack::open(&to)?.verify(progress)?;
    } else {
        let part = to.with_extension("part");
        let checked = std::fs::copy(file, &part)
            .map_err(copy_error(&part))
            .and_then(|_| Ok(Pack::open(&part)?.verify(progress)?));
        if let Err(e) = checked {
            let _ = std::fs::remove_file(&part);
            // Say which file the player should replace.
            return Err(match e {
                InstallError::Pack(PackError::Damaged { what, .. }) => {
                    InstallError::Pack(PackError::Damaged {
                        path: file.to_path_buf(),
                        what,
                    })
                }
                e => e,
            });
        }
        std::fs::rename(&part, &to).map_err(copy_error(&to))?;
    }
    let pack = Pack::open(&to)?;
    Ok(Installed {
        path: to,
        pack: Ok(Arc::new(pack)),
    })
}

/// A map's name as part of a file name.
fn file_stem(map: &str) -> String {
    map.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Size as a player reads it.
pub fn size_label(bytes: u64) -> String {
    let mb = bytes as f64 / 1.0e6;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{mb:.0} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sortie-terrain/tests/data/sample.sortiepack")
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sortie-packs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("makes a folder");
        dir
    }

    #[test]
    fn installs_and_finds_a_pack() {
        let dir = scratch("good");
        let nowhere = dir.join("nothing");
        assert!(list(&nowhere, &dir).is_empty());
        let i = install(&sample(), &dir, |_| {}).expect("installs");
        assert!(i.is_for("sierra"));
        let packs = list(&nowhere, &dir);
        assert_eq!(packs.len(), 1);
        assert!(find(&packs, "sierra").is_some());
        assert!(find(&packs, "nordland").is_none());
        // Again from its own place.
        install(&i.path, &dir, |_| {}).expect("checks itself");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_does_not_replace_a_good_one() {
        let dir = scratch("bad");
        install(&sample(), &dir, |_| {}).expect("installs");
        let mut bytes = std::fs::read(sample()).expect("reads");
        let last = bytes.len() - 50;
        bytes[last] ^= 0x40;
        let bad = dir.join("download.sortiepack");
        std::fs::write(&bad, &bytes).expect("writes");
        let e = install(&bad, &dir, |_| {}).expect_err("is damaged");
        assert!(e.to_string().contains("download.sortiepack"), "{e}");
        let packs = list(&dir.join("nothing"), &dir);
        assert_eq!(packs.len(), 1);
        assert!(find(&packs, "sierra").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_file_is_listed_with_its_reason() {
        let dir = scratch("broken");
        let packs_dir = folder(&dir);
        std::fs::create_dir_all(&packs_dir).expect("makes a folder");
        std::fs::write(packs_dir.join(OFFERS[1].file), b"half a download").expect("writes");
        let packs = list(&dir.join("nothing"), &dir);
        assert!(packs[0].is_for("sierra"));
        assert!(packs[0].pack.is_err());
        assert!(find(&packs, "sierra").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn offers_state_their_size() {
        // GitHub takes no file of 2 GB.
        assert!(
            OFFERS
                .iter()
                .all(|o| (1_000_000..1_900_000_000).contains(&o.size_bytes))
        );
    }

    #[test]
    fn every_view_has_both_pictures_in_the_shape_of_the_card() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/pictures");
        for name in OFFERS.iter().flat_map(|o| o.views).flat_map(View::pair) {
            let head = std::fs::read(dir.join(format!("{name}.png"))).expect(&name);
            assert_eq!(&head[..8], b"\x89PNG\r\n\x1a\n", "{name}");
            let side = |at: usize| {
                let b = head[at..at + 4].try_into().expect("four bytes");
                u32::from_be_bytes(b) as f32
            };
            let shape = side(20) / side(16);
            let off = shape - sortie_render::ui::PICTURE_SHAPE;
            assert!(off.abs() < 0.002, "{name}: {shape}");
        }
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size_label(912_300_000), "912 MB");
        assert_eq!(size_label(1_240_000_000), "1.2 GB");
    }
}
