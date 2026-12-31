//! The finishing touches of the sky, each of which can be left out.

use serde::{Deserialize, Serialize};

/// Which of them are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkyEffects {
    /// Shafts of light under broken cloud.
    pub shafts: bool,
    /// The jet's shadow on a cloud, ringed with colour.
    pub glory: bool,
    /// Contrails.
    pub contrails: bool,
    /// Lightning, and the thunder after it.
    pub lightning: bool,
    /// Rain under thunderclouds.
    pub rain: bool,
    /// Drops on the canopy.
    pub drops: bool,
}

/// One of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyEffect {
    Shafts,
    Glory,
    Contrails,
    Lightning,
    Rain,
    Drops,
}

impl SkyEffect {
    pub const ALL: [Self; 6] = [
        Self::Shafts,
        Self::Glory,
        Self::Contrails,
        Self::Lightning,
        Self::Rain,
        Self::Drops,
    ];

    /// Name on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Self::Shafts => "shafts",
            Self::Glory => "glory",
            Self::Contrails => "contrails",
            Self::Lightning => "lightning",
            Self::Rain => "rain",
            Self::Drops => "drops",
        }
    }
}

impl Default for SkyEffects {
    fn default() -> Self {
        Self::all(true)
    }
}

impl SkyEffects {
    /// Every effect on, or every one off.
    pub fn all(on: bool) -> Self {
        Self {
            shafts: on,
            glory: on,
            contrails: on,
            lightning: on,
            rain: on,
            drops: on,
        }
    }

    pub fn has(&self, e: SkyEffect) -> bool {
        match e {
            SkyEffect::Shafts => self.shafts,
            SkyEffect::Glory => self.glory,
            SkyEffect::Contrails => self.contrails,
            SkyEffect::Lightning => self.lightning,
            SkyEffect::Rain => self.rain,
            SkyEffect::Drops => self.drops,
        }
    }

    pub fn set(&mut self, e: SkyEffect, on: bool) {
        *match e {
            SkyEffect::Shafts => &mut self.shafts,
            SkyEffect::Glory => &mut self.glory,
            SkyEffect::Contrails => &mut self.contrails,
            SkyEffect::Lightning => &mut self.lightning,
            SkyEffect::Rain => &mut self.rain,
            SkyEffect::Drops => &mut self.drops,
        } = on;
    }

    /// Reads `all`, `none`, or names with commas between them.
    pub fn parse(list: &str) -> Result<Self, String> {
        match list {
            "all" => return Ok(Self::all(true)),
            "none" => return Ok(Self::all(false)),
            _ => {}
        }
        let mut out = Self::all(false);
        for name in list.split(',') {
            let e = SkyEffect::ALL
                .into_iter()
                .find(|e| e.name() == name.trim())
                .ok_or_else(|| format!("no sky effect `{name}`"))?;
            out.set(e, true);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_effect_is_switched_on_its_own() {
        for e in SkyEffect::ALL {
            let one = SkyEffects::parse(e.name()).expect("a name");
            for other in SkyEffect::ALL {
                assert_eq!(one.has(other), other == e);
            }
        }
        assert_eq!(SkyEffects::parse("all"), Ok(SkyEffects::default()));
        assert_eq!(SkyEffects::parse("none"), Ok(SkyEffects::all(false)));
        assert!(SkyEffects::parse("rain,snow").is_err());
    }
}
