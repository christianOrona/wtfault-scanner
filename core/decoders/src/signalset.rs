//! Community signal definitions, in the OBDb signalset format.
//!
//! # What this is for
//!
//! The legislated OBD-II PIDs are a small, standard set, and this build already
//! ships decoders for them. Everything a manufacturer adds beyond that —
//! transmission temperature on a Ford, state of charge on a hybrid, the several
//! hundred parameters behind service `0x22` — is undocumented unless somebody
//! has written it down. [OBDb](https://obdb.community) is a community that has,
//! for around 740 vehicles, one repository per make and model.
//!
//! Without something like this, an agent asked "what is my transmission
//! temperature" on a vehicle outside the legislated set has two options: guess
//! at a data identifier, or say it cannot know. The first is the behaviour this
//! project exists to refuse and the second is unhelpful. A catalogue turns it
//! into a third option — *ask the vehicle a question somebody has recorded, and
//! report what it answers* — which is neither guessing nor giving up.
//!
//! # What it is not
//!
//! **These definitions are claims, not measurements.** Nobody in this process
//! has verified that a given identifier exists on the vehicle in front of you,
//! that it means what the catalogue says, or that the scaling is right for your
//! model year. A catalogue entry is [`SourceKind::ProfileData`] and
//! [`VerificationStatus::Unverified`] — somebody's recorded observation — and it
//! stays that way until this vehicle has been shown to answer it sensibly.
//!
//! Two consequences are deliberate and load-bearing:
//!
//! * A signal decoded through a catalogue entry carries the catalogue as the
//!   source of its *interpretation*, even though the bytes themselves were
//!   measured. "Your truck returned these bytes, and a community definition
//!   says they mean 96 °C" is a different claim from "your truck reported
//!   96 °C", and only the first one is true.
//! * A definition that does not apply to this model year is not offered. The
//!   year filter fails closed: a definition with no stated range applies to the
//!   whole model, and one with a range applies only inside it.
//!
//! # Licence
//!
//! OBDb data is CC BY-SA 4.0. It is *data*, kept separate from this crate's
//! code, and any bundled copy must carry its attribution and licence. Nothing
//! in this module embeds catalogue content — it reads what the caller supplies.

use aim_types::{SourceKind, VerificationStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One vehicle's signal definitions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalSet {
    /// Every command this vehicle is said to answer.
    #[serde(default)]
    pub commands: Vec<CommandDef>,
}

/// One request, and the signals its reply is said to carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandDef {
    /// Request header — the module to address, e.g. `7E0` or `18DA10F1`.
    ///
    /// A string rather than a number, which is what lets the same field carry
    /// an 11-bit and a 29-bit address. Storing this as an integer is the exact
    /// assumption that made this project a single-make scanner.
    pub hdr: String,
    /// Response address to match, when the catalogue states one.
    #[serde(default)]
    pub rax: Option<String>,
    /// Extended address, when the module sits behind one. This build does not
    /// speak extended addressing, so such an entry is never asked: without the
    /// extra byte the question reaches a different module.
    #[serde(default)]
    pub eax: Option<String>,
    /// Diagnostic session the module must be put in first. Never asked either:
    /// a reading is not a reason to open a session.
    #[serde(default)]
    pub din: Option<String>,
    /// Service and parameter, as hex strings: `{"22": "F40C"}`.
    ///
    /// A map because that is the shape OBDb uses. In practice it holds exactly
    /// one entry, and anything else is rejected rather than guessed at.
    pub cmd: BTreeMap<String, String>,
    /// Suggested poll rate in Hz. Advisory only.
    #[serde(default)]
    pub freq: Option<f64>,
    /// Model years this command applies to.
    #[serde(default)]
    pub filter: Option<YearFilter>,
    /// The signals carried in the reply.
    #[serde(default)]
    pub signals: Vec<SignalDef>,
}

/// Model years a definition applies to. Absent bounds are open.
///
/// Read the way OBDb's own tools read it: `from` below `to` is a range, `from`
/// above `to` is everything outside the gap between them, and `years` adds
/// single years. A 2019 F-250 is inside `{"to": 2010, "from": 2017}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearFilter {
    /// First model year, inclusive.
    #[serde(default)]
    pub from: Option<u16>,
    /// Last model year, inclusive.
    #[serde(default)]
    pub to: Option<u16>,
    /// Single model years included as well.
    #[serde(default)]
    pub years: Vec<u16>,
}

impl YearFilter {
    /// Whether `year` falls inside this filter.
    pub fn contains(&self, year: u16) -> bool {
        let in_range = match (self.from, self.to) {
            (Some(from), Some(to)) if from > to => year >= from || year <= to,
            (Some(from), Some(to)) => (from..=to).contains(&year),
            (Some(from), None) => year >= from,
            (None, Some(to)) => year <= to,
            (None, None) => self.years.is_empty(),
        };
        in_range || self.years.contains(&year)
    }
}

/// One value within a reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalDef {
    /// Catalogue identifier, e.g. `F150_RPM`.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Grouping the catalogue files it under, e.g. `Engine`.
    #[serde(default)]
    pub path: Option<String>,
    /// How to read it out of the reply.
    pub fmt: Fmt,
    /// Standard metric name, when the catalogue maps it to one.
    #[serde(rename = "suggestedMetric", default)]
    pub suggested_metric: Option<String>,
    /// Free text from the catalogue.
    #[serde(default)]
    pub description: Option<String>,
}

/// Where a value sits in the reply and how to scale it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fmt {
    /// Width in bits.
    #[serde(default)]
    pub len: u32,
    /// Bit index where the value starts, counted from the start of the
    /// payload. Absent means it starts at the beginning.
    #[serde(default)]
    pub bix: Option<u32>,
    /// Least significant byte first.
    #[serde(default)]
    pub blsb: bool,
    /// Two's-complement when true.
    #[serde(default)]
    pub sign: bool,
    /// Multiply by this before dividing.
    #[serde(default)]
    pub mul: Option<f64>,
    /// Divide by this.
    #[serde(default)]
    pub div: Option<f64>,
    /// Add this last.
    #[serde(default)]
    pub add: Option<f64>,
    /// Unit string as the catalogue gives it.
    #[serde(default)]
    pub unit: Option<String>,
    /// Lowest plausible value.
    #[serde(default)]
    pub min: Option<f64>,
    /// Highest plausible value.
    #[serde(default)]
    pub max: Option<f64>,
    /// A value at or below this means the module has none to give.
    #[serde(default)]
    pub nullmin: Option<f64>,
    /// A value at or above this means the module has none to give.
    #[serde(default)]
    pub nullmax: Option<f64>,
    /// Enumerated meanings, keyed by raw value.
    #[serde(default)]
    pub map: Option<BTreeMap<String, MapEntry>>,
}

/// One enumerated value's meaning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapEntry {
    /// Short value label.
    #[serde(default)]
    pub value: Option<String>,
    /// Longer description.
    #[serde(default)]
    pub description: Option<String>,
}

/// What a catalogue definition produced when applied to real bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogReading {
    /// Catalogue signal id.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Scaled numeric value.
    pub value: f64,
    /// Unit, when stated.
    pub unit: Option<String>,
    /// The enumerated label, when this signal is enumerated.
    pub label: Option<String>,
    /// True when the value fell outside the catalogue's own stated bounds.
    ///
    /// A strong hint that this definition does not fit this vehicle, and the
    /// reason a catalogue reading is never promoted to measured on its own.
    pub out_of_stated_range: bool,
    /// True when the catalogue says this value means "nothing to report", such
    /// as the 0 psi of a tire sensor that is asleep.
    pub no_data: bool,
}

impl CommandDef {
    /// Whether this definition is offered for `year`.
    ///
    /// Fails closed: a definition scoped to years outside this vehicle's is not
    /// offered at all, rather than offered with a warning. An unscoped
    /// definition applies to the whole model, which is what the catalogue means
    /// by omitting the filter.
    pub fn applies_to_year(&self, year: Option<u16>) -> bool {
        match (&self.filter, year) {
            (None, _) => true,
            // A scoped definition and no known model year is not a match. We
            // cannot tell whether it applies, and offering it anyway is how a
            // definition for a different generation gets sent to somebody's
            // vehicle.
            (Some(_), None) => false,
            (Some(f), Some(y)) => f.contains(y),
        }
    }

    /// The address to send this to on a vehicle that uses 11-bit or 29-bit
    /// identifiers, in the form the adapter takes.
    ///
    /// OBDb writes a 29-bit header without the parts every one shares: `DA10`
    /// is `18DA10F1`. `None` when the entry is for the other kind of vehicle,
    /// or needs something this build does not do (see [`CommandDef::eax`]).
    pub fn request_address(&self, is_29_bit: bool) -> Option<String> {
        if self.eax.is_some() || self.din.is_some() {
            return None;
        }
        let hdr = self.hdr.trim().to_ascii_uppercase();
        if !hdr.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        match (is_29_bit, hdr.len()) {
            (false, 3) => Some(hdr),
            (true, 4) if hdr.starts_with("DA") => Some(format!("18{hdr}F1")),
            (true, 6) if hdr.starts_with("DA") => Some(format!("18{hdr}")),
            (true, 8) => Some(hdr),
            _ => None,
        }
    }

    /// The service and parameter as bytes, ready to send.
    ///
    /// Returns `None` when the entry is not the single service/parameter pair
    /// the format specifies — malformed catalogue data is skipped rather than
    /// guessed at.
    ///
    /// And `None` when the service is not one that reads. A catalogue
    /// describes readings, and its files come from a folder on disk and from a
    /// download, so the service byte in one is somebody else's say-so. This
    /// used to build a request from whatever was written there: an entry
    /// stating `2E` was a write, and the read that sends a catalogue command
    /// sent it. See [`READ_SERVICES`].
    pub fn request_bytes(&self) -> Option<Vec<u8>> {
        if self.cmd.len() != 1 {
            return None;
        }
        let (service, parameter) = self.cmd.iter().next()?;
        let mut out = hex_bytes(service)?;
        if !matches!(out.as_slice(), [s] if READ_SERVICES.contains(s)) {
            return None;
        }
        out.extend(hex_bytes(parameter)?);
        Some(out)
    }

    /// Whether this entry is a reading this build can ask for.
    pub fn is_read(&self) -> bool {
        self.request_bytes().is_some()
    }

    /// A short description of what this asks for, for a person or a log.
    pub fn describe(&self) -> String {
        let (service, parameter) = match self.cmd.iter().next() {
            Some((s, p)) => (s.as_str(), p.as_str()),
            None => ("?", "?"),
        };
        format!("service {service} parameter {parameter} at header {}", self.hdr)
    }
}

impl SignalDef {
    /// Apply this definition to a reply payload.
    ///
    /// `payload` is the reply with its service echo and parameter id already
    /// removed — the data bytes only.
    ///
    /// Returns `None` when the payload is too short for the definition, which
    /// is itself informative: it means this definition does not describe what
    /// this vehicle actually returned.
    ///
    /// `bix` is where the value starts, not a one-bit field. It was read as
    /// one, which turned the front left tire of an Odyssey (`bix` 80, `len` 16)
    /// into 0 or 1 kPa, and did the same to 102 of the 110 signals in that set.
    pub fn decode(&self, payload: &[u8], bit_offset: u32) -> Option<CatalogReading> {
        let len = self.fmt.len.max(1);
        let mut raw = bits_at(payload, self.fmt.bix.unwrap_or(bit_offset), len)?;
        if self.fmt.blsb {
            // Only whole bytes can be in another order.
            if len % 8 != 0 {
                return None;
            }
            raw = raw.swap_bytes() >> (64 - len);
        }

        let signed = if self.fmt.sign { sign_extend(raw, len) } else { raw as i64 };
        let mut value = signed as f64;
        if let Some(mul) = self.fmt.mul {
            value *= mul;
        }
        if let Some(div) = self.fmt.div {
            if div == 0.0 {
                return None;
            }
            value /= div;
        }
        if let Some(add) = self.fmt.add {
            value += add;
        }

        let label = self.fmt.map.as_ref().and_then(|m| {
            let key = raw.to_string();
            m.get(&key).map(|e| {
                e.description.clone().or_else(|| e.value.clone()).unwrap_or_else(|| key.clone())
            })
        });

        // Checked against the catalogue's own bounds, not against anything this
        // project believes about the vehicle. A value outside them means the
        // definition and the vehicle disagree, and that has to be visible.
        let out_of_stated_range = self.fmt.min.is_some_and(|min| value < min)
            || self.fmt.max.is_some_and(|max| value > max);
        let no_data = self.fmt.nullmin.is_some_and(|min| value <= min)
            || self.fmt.nullmax.is_some_and(|max| value >= max);

        Some(CatalogReading {
            id: self.id.clone(),
            name: self.name.clone(),
            value,
            unit: self.fmt.unit.clone(),
            label,
            out_of_stated_range,
            no_data,
        })
    }

    /// How this reading must be labelled.
    ///
    /// Always unverified. The bytes were measured; the claim that they mean
    /// this was not, and will not be until this vehicle has been shown to
    /// answer this definition sensibly. Promoting a catalogue entry to verified
    /// because it decoded without error would be verifying arithmetic, not the
    /// vehicle.
    pub fn verification(&self) -> VerificationStatus {
        VerificationStatus::Unverified
    }

    /// The origin kind a reading from this definition carries.
    ///
    /// [`SourceKind::ProfileData`] rather than [`SourceKind::Decoder`]: the
    /// arithmetic is ours but the claim that these bits mean this is somebody
    /// else`s recorded observation, and that is the part a reader needs to be
    /// able to weigh.
    pub fn source_kind(&self) -> SourceKind {
        SourceKind::ProfileData
    }
}

impl SignalSet {
    /// Parse an OBDb v3 signalset document.
    pub fn from_json(text: &str) -> Result<SignalSet, String> {
        serde_json::from_str(text).map_err(|e| format!("not a signalset document: {e}"))
    }

    /// Commands offered for a model year, in catalogue order.
    ///
    /// Only the ones that read. An entry that is anything else is not offered
    /// to a person or to a model, so there is nothing to pick.
    pub fn for_year(&self, year: Option<u16>) -> Vec<&CommandDef> {
        self.commands.iter().filter(|c| c.applies_to_year(year) && c.is_read()).collect()
    }

    /// Every signal offered for a model year, with the command that fetches it.
    pub fn signals_for_year(&self, year: Option<u16>) -> Vec<(&CommandDef, &SignalDef)> {
        self.for_year(year)
            .into_iter()
            .flat_map(|c| c.signals.iter().map(move |s| (c, s)))
            .collect()
    }
}

/// The services a catalogue entry may name: current data (01), read by local
/// identifier (21) and read by identifier (22). Every signal set OBDb
/// publishes uses one of these, because a signal is something read.
pub const READ_SERVICES: [u8; 3] = [0x01, 0x21, 0x22];

/// Parse an even-length hex string into bytes.
fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.is_empty() || s.len() % 2 != 0 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// One bit, counted from the most significant bit of byte zero.
fn bit_at(payload: &[u8], index: u32) -> Option<u8> {
    let byte = payload.get((index / 8) as usize)?;
    Some((byte >> (7 - (index % 8))) & 1)
}

/// `len` bits starting at `offset`, counted from the most significant bit of
/// byte zero. Returns `None` when the payload is too short to contain them.
fn bits_at(payload: &[u8], offset: u32, len: u32) -> Option<u64> {
    if len == 0 || len > 64 {
        return None;
    }
    let end = offset.checked_add(len)?;
    if end > (payload.len() as u32).checked_mul(8)? {
        return None;
    }
    let mut out: u64 = 0;
    for i in 0..len {
        out = (out << 1) | u64::from(bit_at(payload, offset + i)?);
    }
    Some(out)
}

/// Reinterpret the low `len` bits of `raw` as two's-complement.
fn sign_extend(raw: u64, len: u32) -> i64 {
    if len == 0 || len >= 64 {
        return raw as i64;
    }
    let sign_bit = 1u64 << (len - 1);
    if raw & sign_bit != 0 {
        (raw as i64) - (1i64 << len)
    } else {
        raw as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries quoted from the OBDb Ford-F-150 signalset, which is the shape
    /// this has to read. Kept verbatim so a format change is a test failure
    /// rather than a surprise on somebody's truck.
    const F150: &str = r#"{
      "commands": [
        {
          "hdr": "7E0",
          "rax": "7E8",
          "cmd": {"22": "F40C"},
          "freq": 2,
          "signals": [
            {"id": "F150_RPM", "path": "Engine",
             "fmt": {"len": 16, "max": 16383.75, "div": 4, "unit": "rpm"},
             "name": "Engine speed"}
          ]
        },
        {
          "hdr": "7E0",
          "cmd": {"22": "F42F"},
          "filter": {"from": 2015, "to": 2020},
          "signals": [
            {"id": "F150_FLI", "path": "Fuel",
             "fmt": {"len": 8, "max": 100, "mul": 100, "div": 255, "unit": "percent"},
             "name": "Fuel level", "suggestedMetric": "fuelTankLevel"}
          ]
        }
      ]
    }"#;

    #[test]
    fn the_real_catalogue_shape_parses() {
        let set = SignalSet::from_json(F150).unwrap();
        assert_eq!(set.commands.len(), 2);
        let rpm = &set.commands[0];
        assert_eq!(rpm.hdr, "7E0");
        assert_eq!(rpm.rax.as_deref(), Some("7E8"));
        // Service 0x22 is UDS ReadDataByIdentifier: the catalogue's value is
        // that it covers manufacturer identifiers, not just legislated PIDs.
        assert_eq!(rpm.request_bytes().unwrap(), vec![0x22, 0xF4, 0x0C]);
        assert_eq!(rpm.signals[0].id, "F150_RPM");
    }

    /// A header is a string so that a 29-bit module is expressible. Storing it
    /// as a number is the assumption that made this a single-make scanner.
    #[test]
    fn a_29_bit_header_survives_the_round_trip() {
        let json = r#"{"commands":[{"hdr":"18DA10F1","cmd":{"22":"F190"},"signals":[]}]}"#;
        let set = SignalSet::from_json(json).unwrap();
        assert_eq!(set.commands[0].hdr, "18DA10F1");
        assert_eq!(set.commands[0].request_bytes().unwrap(), vec![0x22, 0xF1, 0x90]);
    }

    #[test]
    fn scaling_follows_the_catalogue_arithmetic() {
        let set = SignalSet::from_json(F150).unwrap();
        // 16 bits, divided by four: 0x0BB8 = 3000, so 750 rpm.
        let rpm = set.commands[0].signals[0].decode(&[0x0B, 0xB8], 0).unwrap();
        assert!((rpm.value - 750.0).abs() < f64::EPSILON, "{}", rpm.value);
        assert_eq!(rpm.unit.as_deref(), Some("rpm"));
        assert!(!rpm.out_of_stated_range);

        // 8 bits, x100/255: 0xFF is a full tank.
        let fuel = set.commands[1].signals[0].decode(&[0xFF], 0).unwrap();
        assert!((fuel.value - 100.0).abs() < 1e-9, "{}", fuel.value);
    }

    /// A value outside the catalogue's own bounds means the definition and the
    /// vehicle disagree. That has to be visible, not silently returned.
    #[test]
    fn a_reading_outside_the_stated_range_says_so() {
        let def = SignalDef {
            id: String::from("X"),
            name: String::from("X"),
            path: None,
            fmt: Fmt { len: 8, max: Some(100.0), ..Default::default() },
            suggested_metric: None,
            description: None,
        };
        assert!(def.decode(&[200], 0).unwrap().out_of_stated_range);
        assert!(!def.decode(&[50], 0).unwrap().out_of_stated_range);
    }

    /// The year filter fails closed, including when the year is unknown.
    #[test]
    fn a_definition_for_another_generation_is_not_offered() {
        let set = SignalSet::from_json(F150).unwrap();
        // Unscoped commands always apply; the scoped one only inside its range.
        assert_eq!(set.for_year(Some(2017)).len(), 2);
        assert_eq!(set.for_year(Some(2023)).len(), 1);
        assert_eq!(set.for_year(Some(2010)).len(), 1);
        // No model year: a scoped definition cannot be shown to apply, so it is
        // not offered. Offering it anyway is how a definition for a different
        // generation reaches somebody's vehicle.
        assert_eq!(set.for_year(None).len(), 1);
    }

    #[test]
    fn a_signed_signal_reads_negative() {
        let def = SignalDef {
            id: String::from("T"),
            name: String::from("Ambient"),
            path: None,
            fmt: Fmt {
                len: 8,
                sign: true,
                unit: Some(String::from("celsius")),
                ..Default::default()
            },
            suggested_metric: None,
            description: None,
        };
        assert_eq!(def.decode(&[0xFF], 0).unwrap().value, -1.0);
        assert_eq!(def.decode(&[0x0A], 0).unwrap().value, 10.0);
    }

    #[test]
    fn a_single_bit_signal_reads_its_bit() {
        let def = SignalDef {
            id: String::from("B"),
            name: String::from("Brake"),
            path: None,
            fmt: Fmt { len: 1, bix: Some(3), ..Default::default() },
            suggested_metric: None,
            description: None,
        };
        // 0b0001_0000: bit 3 counted from the top is set.
        assert_eq!(def.decode(&[0b0001_0000], 0).unwrap().value, 1.0);
        assert_eq!(def.decode(&[0b0000_0000], 0).unwrap().value, 0.0);
    }

    fn signal(json: &str) -> SignalDef {
        serde_json::from_str(json).unwrap()
    }

    /// Quoted from OBDb's Honda-Odyssey set: four tires in one reply.
    #[test]
    fn a_value_part_way_through_a_reply_is_read_whole() {
        let fl = signal(
            r#"{"id":"ODYSSEY_TP_FL","name":"Front left tire pressure",
                "fmt":{"bix":80,"len":16,"max":65535,"unit":"kilopascal"}}"#,
        );
        let mut reply = [0u8; 16];
        reply[10] = 0x00;
        reply[11] = 0xEB;
        assert_eq!(fl.decode(&reply, 0).unwrap().value, 235.0);
        assert!(fl.decode(&reply[..11], 0).is_none(), "too short for this definition");
    }

    #[test]
    fn a_value_sent_low_byte_first_is_turned_round() {
        let s = signal(r#"{"id":"X","name":"X","fmt":{"len":16,"blsb":true}}"#);
        assert_eq!(s.decode(&[0x34, 0x12], 0).unwrap().value, f64::from(0x1234));
        let odd = signal(r#"{"id":"X","name":"X","fmt":{"len":12,"blsb":true}}"#);
        assert!(odd.decode(&[0x34, 0x12], 0).is_none());
    }

    /// Quoted from OBDb's Ford-F-250 set: a sensor that is asleep sends 0.
    #[test]
    fn a_value_that_means_there_is_none_says_so() {
        let tire = signal(
            r#"{"id":"F250_TP_FL","name":"Front left tire pressure",
                "fmt":{"len":16,"max":150,"div":20,"nullmin":0,"nullmax":150,"unit":"psi"}}"#,
        );
        assert!(tire.decode(&[0x00, 0x00], 0).unwrap().no_data);
        assert!(tire.decode(&[0x0B, 0xB8], 0).unwrap().no_data);
        let real = tire.decode(&[0x04, 0x20], 0).unwrap();
        assert!(!real.no_data);
        assert!((real.value - 52.8).abs() < 1e-9);
    }

    #[test]
    fn year_filters_are_read_as_obdb_reads_them() {
        let f = |json: &str| serde_json::from_str::<YearFilter>(json).unwrap();
        let gap = f(r#"{"to":2010,"from":2017}"#);
        assert!(gap.contains(2010) && gap.contains(2017) && gap.contains(2019));
        assert!(!gap.contains(2011) && !gap.contains(2016));
        let one = f(r#"{"from":2018,"to":2018}"#);
        assert!(one.contains(2018) && !one.contains(2019));
        let listed = f(r#"{"years":[2012,2014]}"#);
        assert!(listed.contains(2014) && !listed.contains(2013));
        let both = f(r#"{"from":2020,"years":[2012]}"#);
        assert!(both.contains(2012) && both.contains(2021) && !both.contains(2019));
        assert!(f("{}").contains(1999));
    }

    #[test]
    fn a_short_29_bit_header_becomes_the_whole_address() {
        let to = |hdr: &str, wide: bool| {
            let json = format!(r#"{{"hdr":"{hdr}","cmd":{{"22":"6001"}}}}"#);
            serde_json::from_str::<CommandDef>(&json).unwrap().request_address(wide)
        };
        assert_eq!(to("DA26", true).as_deref(), Some("18DA26F1"));
        assert_eq!(to("DA26F1", true).as_deref(), Some("18DA26F1"));
        assert_eq!(to("18DA10F1", true).as_deref(), Some("18DA10F1"));
        assert_eq!(to("726", false).as_deref(), Some("726"));
        // Written for the other kind of vehicle.
        assert_eq!(to("DA26", false), None);
        assert_eq!(to("726", true), None);
        assert_eq!(to("ZZZ", false), None);
    }

    /// Asked without its extended address, a Toyota tire command reaches
    /// whatever else listens at 750.
    #[test]
    fn an_entry_that_needs_more_than_a_header_is_not_asked() {
        for extra in [r#""eax":"2A""#, r#""din":"03""#] {
            let json = format!(r#"{{"hdr":"750",{extra},"cmd":{{"21":"30"}}}}"#);
            let c: CommandDef = serde_json::from_str(&json).unwrap();
            assert_eq!(c.request_address(false), None, "{extra}");
        }
    }

    /// A definition longer than the reply describes a different vehicle. Saying
    /// so beats returning a number built from bytes that were not there.
    #[test]
    fn a_definition_too_long_for_the_reply_decodes_to_nothing() {
        let set = SignalSet::from_json(F150).unwrap();
        assert!(set.commands[0].signals[0].decode(&[0x0B], 0).is_none());
        assert!(set.commands[0].signals[0].decode(&[], 0).is_none());
    }

    #[test]
    fn malformed_catalogue_entries_are_skipped_rather_than_guessed_at() {
        let json = r#"{"commands":[
            {"hdr":"7E0","cmd":{"22":"F4","01":"0C"},"signals":[]},
            {"hdr":"7E0","cmd":{"2":"F40C"},"signals":[]},
            {"hdr":"7E0","cmd":{"22":"ZZ"},"signals":[]}
        ]}"#;
        let set = SignalSet::from_json(json).unwrap();
        for c in &set.commands {
            assert!(c.request_bytes().is_none(), "{:?} should not produce a request", c.cmd);
        }
    }

    /// A catalogue file cannot describe anything but a read.
    ///
    /// Every service identifier there is, in the place a file states one. The
    /// ones that produce a request are the three that read, and an entry that
    /// names any other is not offered at all.
    #[test]
    fn a_catalogue_entry_that_is_not_a_read_is_never_a_request() {
        let mut requested = Vec::new();
        for service in 0..=u8::MAX {
            let json = format!(
                r#"{{"commands":[{{"hdr":"7A0","cmd":{{"{service:02X}":"DE0100"}},
                    "signals":[{{"id":"X","name":"x","fmt":{{"len":8}}}}]}}]}}"#
            );
            let set = SignalSet::from_json(&json).unwrap();
            let offered = set.for_year(Some(2019)).len() + set.signals_for_year(None).len();
            match set.commands[0].request_bytes() {
                Some(bytes) => {
                    assert_eq!(bytes[0], service);
                    assert_eq!(offered, 2, "a read is offered");
                    requested.push(service);
                }
                None => assert_eq!(offered, 0, "service {service:02X} was offered"),
            }
        }
        assert_eq!(requested, READ_SERVICES.to_vec());

        // By name, the ones that would do damage: clear, reset, clear fault
        // memory, security, write, actuator control, routine, programming.
        for service in ["04", "11", "14", "27", "2E", "2F", "31", "34", "10"] {
            let json = format!(r#"{{"commands":[{{"hdr":"726","cmd":{{"{service}":"01"}}}}]}}"#);
            let set = SignalSet::from_json(&json).unwrap();
            assert!(set.commands[0].request_bytes().is_none(), "service {service}");
            assert!(!set.commands[0].is_read());
        }
    }

    /// Everything shipped is a read, so the rule above costs nothing.
    #[test]
    fn every_shipped_catalogue_entry_is_a_read() {
        let set = SignalSet::from_json(include_str!(
            "../../../vehicle-profiles/catalog/obdb/Ford-F-150.json"
        ))
        .unwrap();
        assert!(!set.commands.is_empty());
        for c in &set.commands {
            assert!(c.is_read(), "{} is not a read", c.describe());
        }
    }

    /// A catalogue entry is somebody's claim about a vehicle, and decoding it
    /// without error verifies arithmetic rather than the vehicle.
    #[test]
    fn a_catalogue_reading_is_never_verified_by_decoding_cleanly() {
        let set = SignalSet::from_json(F150).unwrap();
        assert_eq!(set.commands[0].signals[0].verification(), VerificationStatus::Unverified);
    }
}
