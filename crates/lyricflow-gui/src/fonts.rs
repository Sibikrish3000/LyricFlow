//! The font lyrics are drawn with: one of the system's, in bold.

use std::sync::Arc;

use eframe::egui::{FontData, FontDefinitions, FontFamily};
use fontique::{Attributes, Collection, CollectionOptions, FontWeight, QueryFamily, QueryStatus, SourceCache};

/// The family lyrics are drawn in.
pub const LYRICS: &str = "lyrics";
/// The first one there is, unless the user chose.
const DEFAULTS: &[&str] = &["Avenir Next", "Helvetica Neue", "Segoe UI", "Inter", "Noto Sans"];

pub struct System {
    fonts: Collection,
    files: SourceCache,
}

impl System {
    pub fn load() -> Self {
        Self::new(true)
    }

    /// Only what is built in, the same on every computer.
    #[cfg(test)]
    pub fn empty() -> Self {
        Self::new(false)
    }

    fn new(system_fonts: bool) -> Self {
        Self { fonts: Collection::new(CollectionOptions { shared: false, system_fonts }), files: SourceCache::default() }
    }

    pub fn names(&mut self) -> Vec<String> {
        // Those with a dot are the system's own.
        let mut names: Vec<String> = self.fonts.family_names().filter(|n| !n.starts_with('.')).map(str::to_owned).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
    }

    /// Characters the font doesn't have come from egui's fonts, then from the system's.
    pub fn definitions(&mut self, chosen: Option<&str>) -> FontDefinitions {
        let mut defs = FontDefinitions::default();
        let mut family = defs.families[&FontFamily::Proportional].clone();
        let mut query = self.fonts.query(&mut self.files);
        query.set_families(chosen.into_iter().chain(DEFAULTS.iter().copied()).map(QueryFamily::Named));
        query.set_attributes(Attributes { weight: FontWeight::BOLD, ..Default::default() });
        query.matches_with(|f| {
            defs.font_data.insert(LYRICS.into(), Arc::new(FontData::from_blob(f.blob.clone().into_raw_parts().0, f.index)));
            family.insert(0, LYRICS.into());
            QueryStatus::Stop
        });
        defs.families.insert(FontFamily::Name(LYRICS.into()), family);
        defs
    }
}
