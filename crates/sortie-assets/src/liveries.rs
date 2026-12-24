//! The liveries of a jet: `liveries.ron` beside its models, and one colour
//! picture per tier for each. Mesh, texture coordinates and every other
//! picture stay those of the model.

use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::AssetError;
use crate::image_decode::decode_embedded_image;
use crate::types::{AircraftAssetTier, DecodedImage};

/// The paint inside the model itself. Every jet has it, and it stands in for
/// a livery that a jet or a copy of the game does not have.
pub const STANDARD: &str = "standard";
/// What enemies wear unless a mission says otherwise.
pub const AGGRESSOR: &str = "aggressor";
/// What the jets of an airshow wear.
pub const DISPLAY: &str = "display";

/// Longest livery id in bytes, because it goes over the network.
pub const MAX_LIVERY_ID: usize = 16;

/// One livery of one jet.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Livery {
    /// Short name in files, on the command line and on the network.
    pub id: String,
    /// Name on screen.
    pub name: String,
    /// Path of the colour picture beside `liveries.ron`, without the ending
    /// `_<tier>.png`. Without it the model's own picture is used. Where it is
    /// not opaque the skin is bare metal, on High.
    #[serde(default)]
    pub picture: Option<String>,
    /// Multiplies the roughness of the paint: below 1 is glossier.
    #[serde(default = "one")]
    pub roughness: f32,
    /// What the others of the squadron wear, if not the same.
    #[serde(default)]
    pub wingmen: Option<String>,
}

fn one() -> f32 {
    1.0
}

/// Every livery of one jet, in the order the Hangar shows them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Liveries {
    liveries: Vec<Livery>,
}

impl Default for Liveries {
    /// Only the paint of the model.
    fn default() -> Self {
        Self {
            liveries: vec![Livery {
                id: STANDARD.to_owned(),
                name: "Standard".to_owned(),
                picture: None,
                roughness: 1.0,
                wingmen: None,
            }],
        }
    }
}

impl Liveries {
    /// Reads `liveries.ron` in `aircraft_dir`. A jet without the file has only
    /// its standard paint.
    pub fn load(aircraft_dir: &Path) -> Result<Self, AssetError> {
        let path = aircraft_dir.join("liveries.ron");
        if !path.is_file() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path).map_err(|source| AssetError::Io {
            path: path.clone(),
            source,
        })?;
        Self::parse(&text).map_err(|detail| AssetError::Liveries { path, detail })
    }

    fn parse(text: &str) -> Result<Self, String> {
        let all: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        let list = &all.liveries;
        if list.first().map(|l| (l.id.as_str(), &l.picture)) != Some((STANDARD, &None)) {
            return Err(format!(
                "the first livery must be `{STANDARD}`, without a picture"
            ));
        }
        for (i, l) in list.iter().enumerate() {
            // Other characters do not pass the network.
            let plain =
                |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
            if l.id.is_empty() || l.id.len() > MAX_LIVERY_ID || !l.id.bytes().all(plain) {
                return Err(format!(
                    "livery id `{}` is not 1 to {MAX_LIVERY_ID} of a-z 0-9 - _",
                    l.id
                ));
            }
            if list[..i].iter().any(|other| other.id == l.id) {
                return Err(format!("livery `{}` is listed twice", l.id));
            }
            if i > 0 && l.picture.is_none() {
                return Err(format!("livery `{}` has no picture", l.id));
            }
            if let Some(w) = &l.wingmen
                && !list.iter().any(|other| other.id == *w)
            {
                return Err(format!("livery `{}` names unknown wingmen `{w}`", l.id));
            }
        }
        Ok(all)
    }

    /// All of them; `standard` is the first.
    pub fn iter(&self) -> impl Iterator<Item = &Livery> {
        self.liveries.iter()
    }

    /// The livery with this id, if the jet has it.
    pub fn find(&self, id: &str) -> Option<&Livery> {
        self.iter().find(|l| l.id == id)
    }

    /// What the wingmen of a jet in livery `id` wear.
    pub fn wingmen_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.find(id)
            .and_then(|l| l.wingmen.as_deref())
            .unwrap_or(id)
    }
}

impl Livery {
    /// Reads the picture for `tier`, or gives `None` for the model's own.
    pub fn load_picture(
        &self,
        aircraft_dir: &Path,
        tier: AircraftAssetTier,
    ) -> Result<Option<DecodedImage>, AssetError> {
        let Some(stem) = &self.picture else {
            return Ok(None);
        };
        let path = aircraft_dir.join(format!("{stem}_{}.png", tier.name()));
        let bytes = fs::read(&path).map_err(|source| AssetError::Io {
            path: path.clone(),
            source,
        })?;
        let label = path.display().to_string();
        decode_embedded_image(&label, &self.id, Some("image/png"), &bytes).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_glb;

    #[test]
    fn a_jet_without_the_file_has_its_standard_paint() {
        let l = Liveries::load(Path::new("/nonexistent")).expect("default");
        assert_eq!(l.iter().count(), 1);
        assert!(l.find(STANDARD).is_some());
        assert!(l.find("display").is_none());
        assert_eq!(l.wingmen_of("display"), "display");
    }

    #[test]
    fn faults_in_the_file_are_named() {
        let bad = |t: &str| Liveries::parse(t).expect_err("must fail");
        let std = r#"(id:"standard",name:"S")"#;
        assert!(bad(r#"(liveries:[(id:"a",name:"A")])"#).contains("first livery"));
        assert!(bad(&format!("(liveries:[{std},{std}])")).contains("twice"));
        assert!(bad(&format!("(liveries:[{std},(id:\"a\",name:\"A\")])")).contains("picture"));
        for id in ["", "abcdefghijklmnopq", "Pink", "a b"] {
            let text = format!("(liveries:[{std},(id:\"{id}\",name:\"A\",picture:Some(\"x\"))])");
            assert!(bad(&text).contains("a-z"), "{id}");
        }
        let lost = format!(
            "(liveries:[{std},(id:\"a\",name:\"A\",picture:Some(\"x\"),wingmen:Some(\"b\"))])"
        );
        assert!(bad(&lost).contains("wingmen"));
    }

    #[test]
    fn every_shipped_livery_fits_its_model() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for jet in ["f16c", "f15c", "fa18c", "f22a", "f35a", "xf15"] {
            let dir = data.join(jet);
            let all = Liveries::load(&dir).expect("liveries.ron");
            // The Altair never fights or flies in a squadron.
            let ids: &[&str] = if jet == "xf15" {
                &[STANDARD, "metal", "test", "black"]
            } else {
                assert_eq!(all.wingmen_of("leader"), STANDARD);
                &[STANDARD, AGGRESSOR, DISPLAY, "leader", "black"]
            };
            for id in ids {
                assert!(all.find(id).is_some(), "{jet} lacks {id}");
            }
            for tier in [AircraftAssetTier::High, AircraftAssetTier::Potato] {
                let file = format!("{jet}_{}_lod0.glb", tier.name());
                let model = load_glb(&dir.join(file)).expect("model");
                let own = &model.images[0];
                for l in all.iter().skip(1) {
                    let p = l.load_picture(&dir, tier).expect("picture").expect("some");
                    let what = format!("{jet} {} {}", l.id, tier.name());
                    assert_eq!((p.width, p.height), (own.width, own.height), "{what}");
                    assert_ne!(p.rgba, own.rgba, "{what} is the standard paint");
                }
            }
        }
    }
}
