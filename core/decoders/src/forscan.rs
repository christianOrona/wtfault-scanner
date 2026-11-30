//! FORScan community as-built notes, kept on this machine (#51).
//!
//! # What this is
//!
//! The FORScan community has spent years documenting which as-built bit on a
//! Ford does what: "726-15-01, byte 4, bit 0 is auto-lock". That record is the
//! largest body of Ford configuration knowledge anywhere, and none of it is
//! published under a licence that lets this project redistribute it. It lives
//! in forum threads and spreadsheets.
//!
//! So it never ships. A person who has read those notes can transcribe the ones
//! for their vehicle into a file in `catalog/forscan/` beside their own
//! profiles, and the app reads them as one more source: a community claim about
//! where a setting lives, ranked with the other community claims and below
//! anything measured. The file is theirs, on their disk, and the licence that
//! travels with every answer from it says it may not be redistributed, so no
//! export or shared profile can carry it out by accident.
//!
//! # Nothing is fetched
//!
//! The notes are behind a forum sign-in and are not offered as data. Scraping
//! them would be taking what was not offered. Only what the person put on their
//! own disk is read, and a missing directory is the ordinary state.
//!
//! # A note is never a write
//!
//! Every note becomes a feature definition with an [`Mapping::AsBuiltBits`]
//! mapping and [`VerificationStatus::Unverified`]. The write path cannot
//! execute an as-built mapping at all, and an unverified one cannot be written
//! even once translated. A note says where to look; a measurement on the
//! vehicle decides.
//!
//! # The file
//!
//! ```yaml
//! notes:
//!   - name: "Double honk on lock"
//!     feature: bcm_double_honk        # optional: the catalogue id it is about
//!     makes: [Ford]
//!     models: [F-250, F-350]          # optional; empty means every model
//!     model_years: [2017, 2019]       # optional, inclusive
//!     block: "726-15-01"              # module-block-line, as FORScan writes it
//!     byte: 4                         # 0-4 within that line
//!     mask: 0x01
//!     on: 0x01
//!     off: 0x00
//!     source: "FORScan forum thread on Super Duty as-built"   # where it was read
//! ```
//!
//! A label with two parts (`726-15`) takes `byte` as an offset into the whole
//! block instead of one line. Lines are five data bytes each, so FORScan's
//! `726-15-02` byte 1 is byte 6 of block 15.

use crate::asbuilt::AsBuiltData;
use crate::catalog::{makes_match, models_match};
use crate::features::{Applicability, FeatureDef, Mapping};
use crate::knowledge::{
    Authority, Knowledge, KnowledgeProvider, Licence, MappingAnswer, ProviderInfo, VehicleContext,
};
use aim_types::{RiskClass, VerificationStatus};
use serde::Deserialize;
use std::path::Path;

/// FORScan community notes as a provider.
pub const FORSCAN: ProviderInfo = ProviderInfo {
    id: "forscan",
    name: "FORScan community as-built notes, kept on this machine",
    licence: Licence::LocalOnly,
};

/// Data bytes per as-built line. The sixth byte on a line is a checksum.
const BYTES_PER_LINE: u16 = 5;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteFile {
    notes: Vec<RawNote>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNote {
    name: String,
    #[serde(default)]
    feature: Option<String>,
    makes: Vec<String>,
    #[serde(default)]
    models: Vec<String>,
    #[serde(default)]
    model_years: Option<[u16; 2]>,
    block: String,
    byte: u16,
    mask: u8,
    on: u8,
    off: u8,
    source: String,
    #[serde(default)]
    notes: Option<String>,
}

/// Where in a module's as-built configuration a note points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsBuiltLocation {
    /// Module address, upper-case hex, e.g. `726`.
    pub module: String,
    /// Block number, from one.
    pub block: u16,
    /// Zero-based byte within the whole block.
    pub byte: u16,
    /// Bit mask within that byte.
    pub mask: u8,
}

impl AsBuiltLocation {
    /// Parse `726-15-01` with a byte within the line, or `726-15` with a byte
    /// within the block.
    fn parse(label: &str, byte: u16) -> Result<AsBuiltLocation, String> {
        let parts: Vec<&str> = label.trim().split('-').map(str::trim).collect();
        let bad = || {
            format!(
                "{label:?} is not an as-built label: expected module-block-line, e.g. 726-15-01"
            )
        };
        let (module, block, line) = match parts.as_slice() {
            [m, b] => (*m, *b, None),
            [m, b, l] => (*m, *b, Some(*l)),
            _ => return Err(bad()),
        };
        if module.is_empty() || !module.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let block: u16 = block.parse().map_err(|_| bad())?;
        if block == 0 {
            return Err(format!("{label:?}: blocks are numbered from 1"));
        }
        let byte = match line {
            Some(l) => {
                let line: u16 = l.parse().map_err(|_| bad())?;
                if line == 0 {
                    return Err(format!("{label:?}: lines are numbered from 1"));
                }
                if byte >= BYTES_PER_LINE {
                    return Err(format!(
                        "{label:?}: byte {byte} is past the end of a line, which holds bytes 0-4"
                    ));
                }
                (line - 1) * BYTES_PER_LINE + byte
            }
            None => byte,
        };
        Ok(AsBuiltLocation { module: module.to_ascii_uppercase(), block, byte, mask: 0 })
    }

    /// The data identifier this block is read through on the vehicle.
    pub fn data_identifier(&self) -> Option<u16> {
        AsBuiltData::did_for_block(self.block)
    }

    /// Whether `mapping` points at any of the same bits.
    ///
    /// Overlapping bits rather than an identical mask: a note covering two
    /// bits of a setting and a measurement that found the one that moved are
    /// about the same thing.
    pub fn overlaps(&self, mapping: &Mapping) -> bool {
        match mapping {
            Mapping::DataIdentifierBits { module, did, byte, mask, .. } => {
                module.eq_ignore_ascii_case(&self.module)
                    && Some(*did) == self.data_identifier()
                    && u16::from(*byte) == self.byte
                    && mask & self.mask != 0
            }
            Mapping::AsBuiltBits { block, byte, mask, .. } => {
                AsBuiltLocation::parse(block, u16::from(*byte)).is_ok_and(|l| {
                    l.module == self.module
                        && l.block == self.block
                        && l.byte == self.byte
                        && mask & self.mask != 0
                })
            }
        }
    }
}

/// One transcribed note.
#[derive(Debug, Clone, PartialEq)]
pub struct ForscanNote {
    /// The catalogue feature this note is about, when the person said.
    pub feature: Option<String>,
    /// Models it was written for; empty means every model of the make.
    pub models: Vec<String>,
    /// Where it points.
    pub location: AsBuiltLocation,
    /// The note as a feature definition, so it can be ranked beside the others.
    pub definition: FeatureDef,
}

impl ForscanNote {
    /// Whether this note is about `feature_id`, by name or by the bits it
    /// points at.
    pub fn is_about(&self, feature: &FeatureDef) -> bool {
        self.feature.as_deref() == Some(feature.id.as_str())
            || feature.mapping.as_ref().is_some_and(|m| self.location.overlaps(m))
    }

    /// How much this note has to do with `vehicle`, or `None` for nothing.
    pub fn relevance(&self, vehicle: &VehicleContext) -> Option<Authority> {
        let make = vehicle.make.as_deref()?;
        let applies = &self.definition.applies_to;
        if !applies.makes.iter().any(|m| makes_match(m, make)) {
            return None;
        }
        if let (Some([from, to]), Some(year)) = (applies.model_years, vehicle.year) {
            if year < from || year > to {
                return None;
            }
        }
        let model = vehicle.model.as_deref().map(str::trim).filter(|m| !m.is_empty());
        Some(match model {
            _ if self.models.is_empty() => Authority::CommunityThisModel,
            Some(m) if self.models.iter().any(|n| models_match(n, m)) => {
                Authority::CommunityThisModel
            }
            _ => Authority::CommunityRelatedModel,
        })
    }
}

/// Every note found on this machine.
#[derive(Debug, Clone, Default)]
pub struct ForscanNotes {
    notes: Vec<ForscanNote>,
}

impl ForscanNotes {
    /// Parse one file. `file` names it in each definition's source.
    pub fn parse(text: &str, file: &str) -> Result<Vec<ForscanNote>, String> {
        let raw: NoteFile =
            serde_yaml_ng::from_str(text).map_err(|e| format!("{file} is not valid: {e}"))?;
        raw.notes
            .into_iter()
            .enumerate()
            .map(|(i, n)| note(n, file).map_err(|e| format!("{file}, note {}: {e}", i + 1)))
            .collect()
    }

    /// Read every `.yaml` file in `dir`. Missing is normal; a bad file is a
    /// warning and the rest still load.
    pub fn load_dir(dir: impl AsRef<Path>) -> (ForscanNotes, Vec<String>) {
        let mut out = ForscanNotes::default();
        let mut warnings = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir.as_ref()) else { return (out, warnings) };
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml")
                })
            })
            .collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("unnamed").to_string();
            match std::fs::read_to_string(&path) {
                Ok(text) => match ForscanNotes::parse(&text, &name) {
                    Ok(notes) => out.notes.extend(notes),
                    Err(e) => warnings.push(e),
                },
                Err(e) => warnings.push(format!("{name} could not be read: {e}")),
            }
        }
        (out, warnings)
    }

    /// Add notes, e.g. parsed by a test.
    pub fn extend(&mut self, notes: impl IntoIterator<Item = ForscanNote>) {
        self.notes.extend(notes);
    }

    /// Every note.
    pub fn all(&self) -> &[ForscanNote] {
        &self.notes
    }

    /// How many notes there are.
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    /// Whether there are none, which is the usual state.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Notes about `feature` that apply to `vehicle`, with their weight.
    pub fn about<'a>(
        &'a self,
        feature: &FeatureDef,
        vehicle: &VehicleContext,
    ) -> Vec<(&'a ForscanNote, Authority)> {
        self.notes
            .iter()
            .filter(|n| n.is_about(feature))
            .filter_map(|n| n.relevance(vehicle).map(|a| (n, a)))
            .collect()
    }
}

fn note(n: RawNote, file: &str) -> Result<ForscanNote, String> {
    if n.makes.is_empty() {
        return Err(String::from("a note needs at least one make"));
    }
    if n.mask == 0 {
        return Err(String::from("mask is 0, which points at no bits"));
    }
    if n.on & !n.mask != 0 || n.off & !n.mask != 0 {
        return Err(String::from("on and off must sit under the mask"));
    }
    if n.source.trim().is_empty() {
        return Err(String::from("say where the note was read, so a wrong one can be traced"));
    }
    if let Some([from, to]) = n.model_years {
        if from > to {
            return Err(format!("model_years runs backwards: {from} to {to}"));
        }
    }
    let mut location = AsBuiltLocation::parse(&n.block, n.byte)?;
    location.mask = n.mask;
    let byte = u8::try_from(location.byte).map_err(|_| {
        format!("byte {} is further into the block than a mapping can say", location.byte)
    })?;

    let id = match &n.feature {
        Some(f) => format!("forscan.{f}"),
        None => format!("forscan.{}-{}.{}.{:02x}", location.module, location.block, byte, n.mask),
    };
    let definition = FeatureDef {
        id,
        name: n.name.clone(),
        easy: n.name,
        technical: format!(
            "As-built {}-{:02} byte {} mask {:#04x}: on {:#04x}, off {:#04x}.",
            location.module, location.block, byte, n.mask, n.on, n.off
        ),
        risk: RiskClass::Convenience,
        modules: vec![location.module.clone()],
        applies_to: Applicability {
            makes: n.makes,
            model_years: n.model_years,
            platform: (!n.models.is_empty()).then(|| n.models.join(", ")),
            ..Applicability::default()
        },
        requires: Vec::new(),
        mapping: Some(Mapping::AsBuiltBits {
            block: format!("{}-{:02}", location.module, location.block),
            byte,
            mask: n.mask,
            on: n.on,
            off: n.off,
        }),
        // Always. A note is a claim about vehicles like this one, and nothing
        // in a transcribed forum post can make it a measurement.
        verification: VerificationStatus::Unverified,
        write_verification: None,
        source: Some(format!("FORScan community notes ({file}): {}", n.source.trim())),
        notes: n.notes,
    };
    Ok(ForscanNote { feature: n.feature, models: n.models, location, definition })
}

impl KnowledgeProvider for ForscanNotes {
    fn provider(&self) -> ProviderInfo {
        FORSCAN
    }

    fn mappings<'a>(&'a self, vehicle: &VehicleContext) -> Vec<Knowledge<MappingAnswer<'a>>> {
        self.notes
            .iter()
            .filter_map(|n| {
                let authority = n.relevance(vehicle)?;
                Some(Knowledge::new(
                    MappingAnswer { feature: &n.definition },
                    authority,
                    FORSCAN,
                    n.definition.source.clone().unwrap_or_default(),
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
notes:
  - name: "Lock the doors when driving"
    feature: autolock_doors_when_driving
    makes: [Ford]
    models: [F-250, F-350]
    model_years: [2017, 2019]
    block: "726-15-01"
    byte: 4
    mask: 0x01
    on: 0x01
    off: 0x00
    source: "Super Duty as-built thread"
  - name: "Something on line two"
    makes: [Ford]
    block: "726-15-02"
    byte: 1
    mask: 0x30
    on: 0x10
    off: 0x00
    source: "a spreadsheet"
"#;

    fn notes() -> ForscanNotes {
        let mut n = ForscanNotes::default();
        n.extend(ForscanNotes::parse(FILE, "superduty.yaml").unwrap());
        n
    }

    fn truck(model: Option<&str>, year: u16) -> VehicleContext {
        VehicleContext {
            make: Some(String::from("Ford Motor Company (US, truck)")),
            model: model.map(String::from),
            year: Some(year),
            vin: None,
        }
    }

    /// FORScan's line notation lands on the same byte the app reads through the
    /// block's data identifier: 726-15-01 byte 4 is DE0E byte 4, where a 2019
    /// F-250 keeps auto-lock (vehicle-profiles/ford-f250-2019).
    #[test]
    fn a_line_label_becomes_a_byte_in_the_block() {
        let n = notes();
        let first = &n.all()[0].location;
        assert_eq!((first.module.as_str(), first.block, first.byte), ("726", 15, 4));
        assert_eq!(first.data_identifier(), Some(0xDE0E));
        // Line 2 starts after the five data bytes of line 1.
        assert_eq!(n.all()[1].location.byte, 6);
    }

    #[test]
    fn a_note_overlaps_the_measured_mapping_it_describes() {
        let n = notes();
        let measured = Mapping::DataIdentifierBits {
            module: "726".into(),
            did: 0xDE0E,
            byte: 4,
            mask: 0x01,
            on: 0x01,
            off: 0x00,
        };
        assert!(n.all()[0].location.overlaps(&measured));
        let elsewhere = Mapping::DataIdentifierBits {
            module: "726".into(),
            did: 0xDE0E,
            byte: 4,
            mask: 0x02,
            on: 0x02,
            off: 0x00,
        };
        assert!(!n.all()[0].location.overlaps(&elsewhere));
    }

    /// A note is a community claim and never more, however it is scoped.
    #[test]
    fn notes_rank_as_community_claims_and_never_as_measurements() {
        let n = notes();
        let answers = n.mappings(&truck(Some("F-250"), 2019));
        assert_eq!(answers.len(), 2);
        for a in &answers {
            assert!(!a.authority.is_measurement());
            assert_eq!(a.answer.feature.verification, VerificationStatus::Unverified);
            assert!(a.answer.feature.mapping.as_ref().unwrap().as_data_identifier().is_none());
        }
        assert_eq!(answers[0].authority, Authority::CommunityThisModel);
        // A different model of the same make is told it is one.
        let f150 = n.mappings(&truck(Some("F-150"), 2019));
        assert_eq!(f150[0].authority, Authority::CommunityRelatedModel);
    }

    #[test]
    fn a_note_stays_inside_its_make_and_years() {
        let n = notes();
        assert_eq!(n.mappings(&truck(Some("F-250"), 2021)).len(), 1, "only the unscoped note");
        let honda = VehicleContext { make: Some("Honda".into()), ..truck(None, 2019) };
        assert!(n.mappings(&honda).is_empty());
        assert!(n.mappings(&VehicleContext::unknown()).is_empty());
    }

    /// The licence is what keeps these out of anything shared.
    #[test]
    fn notes_are_never_redistributable_and_say_whose_they_are() {
        assert!(!FORSCAN.licence.may_redistribute());
        assert!(FORSCAN.licence.attribution().unwrap().contains("FORScan"));
        let n = notes();
        assert!(n.all()[0].definition.source.as_deref().unwrap().contains("superduty.yaml"));
    }

    #[test]
    fn a_bad_note_is_refused_with_its_place_in_the_file() {
        let bad = FILE.replace("mask: 0x30", "mask: 0x00");
        let e = ForscanNotes::parse(&bad, "x.yaml").unwrap_err();
        assert!(e.contains("note 2") && e.contains("mask"), "{e}");
        let bad = FILE.replace("byte: 4", "byte: 5");
        assert!(ForscanNotes::parse(&bad, "x.yaml").unwrap_err().contains("past the end"));
        let bad = FILE.replace("\"726-15-01\"", "\"bcm\"");
        assert!(ForscanNotes::parse(&bad, "x.yaml").is_err());
    }

    /// Read at startup from the profiles folder, in their own directory.
    #[test]
    fn the_profiles_folder_supplies_them() {
        let dir = std::env::temp_dir().join(format!("aim-forscan-{}", std::process::id()));
        let notes_dir = dir.join("catalog/forscan");
        std::fs::create_dir_all(&notes_dir).unwrap();
        std::fs::write(notes_dir.join("superduty.yaml"), FILE).unwrap();
        std::fs::write(notes_dir.join("broken.yaml"), "notes: [").unwrap();

        let set = crate::DecoderSet::with_profiles(&dir).unwrap();
        assert_eq!(set.forscan.len(), 2, "the good file loads beside the broken one");
        // And they are not features the app could be asked to change.
        assert!(set.features.all().all(|f| !f.id.starts_with("forscan.")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_directory_is_no_notes_and_no_warning() {
        let (n, w) = ForscanNotes::load_dir("/definitely/not/here");
        assert!(n.is_empty() && w.is_empty());
    }
}
