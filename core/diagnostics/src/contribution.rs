//! Which findings are worth offering back, and which are already published (#51).
//!
//! # Why filter at all
//!
//! The share panel used to offer everything this vehicle had taught. Most of a
//! long history is already written down somewhere: the auto-lock bit on a 2019
//! F-250 ships in this app's own profile, and the FORScan community has
//! documented hundreds of Ford bits. Sending those back is noise for whoever
//! reads the contributions, and it buries the finding nobody has yet.
//!
//! # What counts as already published
//!
//! A finding is left out only when a public source already records the same
//! thing for this vehicle's model:
//!
//! * **the catalogue that ships with the app** (not the owner's own profile
//!   files, which are on their disk and nowhere else), when it has a verified
//!   mapping for the feature that applies to this vehicle, or verified write
//!   evidence for a finding about a write;
//! * **FORScan community notes** the owner keeps locally, when one is about the
//!   same feature or the same bits and was written for this model.
//!
//! Anything else is offered. A note written for another model does not count:
//! confirming it holds on this one is exactly the news worth sending.
//!
//! # Ruled out is never filtered
//!
//! A finding that something does *not* work is offered even when a source
//! documents it, and especially then: it contradicts that source, and it is
//! labelled as doing so. The documented mirror-fold bit that did nothing on a
//! 2019 F-250 is the contribution most worth having.
//!
//! Nothing from a FORScan note goes into the shared text beyond naming it as
//! the source a finding agrees or disagrees with. The notes are not ours to
//! pass on.

use aim_decoders::forscan::ForscanNotes;
use aim_decoders::knowledge::Authority;
use aim_decoders::{FeatureCatalog, FeatureDef, VehicleContext};
use aim_session::{Finding, FindingOutcome};
use std::sync::OnceLock;

/// A finding to offer, with what it says about a public source, if anything.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer<'a> {
    /// The finding.
    pub finding: &'a Finding,
    /// How it stands against what is published, e.g. "contradicts the FORScan
    /// community notes". `None` when nothing published is about it.
    pub against: Option<String>,
}

/// A finding left out because a public source already has it.
#[derive(Debug, Clone, PartialEq)]
pub struct AlreadyPublished<'a> {
    /// The finding.
    pub finding: &'a Finding,
    /// Where it is already written down.
    pub source: String,
}

/// Findings split into what is new and what is already published.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sorted<'a> {
    /// Worth offering, in the order given.
    pub offered: Vec<Offer<'a>>,
    /// Left out, in the order given.
    pub already_published: Vec<AlreadyPublished<'a>>,
}

/// The feature catalogue exactly as it ships, without the owner's own files.
pub fn shipped_features() -> &'static FeatureCatalog {
    static SHIPPED: OnceLock<FeatureCatalog> = OnceLock::new();
    SHIPPED.get_or_init(|| FeatureCatalog::embedded().unwrap_or_default())
}

const SHIPPED: &str = "the feature catalogue that ships with WTFault Scanner";
const NOTES: &str = "the FORScan community notes";

/// What one public record says about a finding's subject.
enum Record {
    /// It already has this, for this model.
    Has(&'static str),
    /// It is about this, and does not settle it for this model.
    Mentions(&'static str, &'static str),
}

/// Split `findings` into what to offer and what is already published.
pub fn sort_out<'a>(
    findings: &'a [Finding],
    vehicle: &VehicleContext,
    shipped: &FeatureCatalog,
    notes: &ForscanNotes,
) -> Sorted<'a> {
    let mut sorted = Sorted::default();
    for finding in findings {
        let records = records_for(&finding.subject, vehicle, shipped, notes);
        if finding.outcome == FindingOutcome::RuledOut {
            let against = records.first().map(|r| match r {
                Record::Has(source) | Record::Mentions(source, _) => {
                    format!("contradicts {source}")
                }
            });
            sorted.offered.push(Offer { finding, against });
            continue;
        }
        if let Some(source) = records.iter().find_map(|r| match r {
            Record::Has(source) => Some(*source),
            Record::Mentions(..) => None,
        }) {
            sorted.already_published.push(AlreadyPublished { finding, source: source.into() });
            continue;
        }
        let against = records.first().map(|r| match r {
            Record::Mentions(source, how) => format!("{how} {source}"),
            Record::Has(source) => format!("agrees with {source}"),
        });
        sorted.offered.push(Offer { finding, against });
    }
    sorted
}

/// Every public record about a `feature.<id>...` subject. Other subjects have
/// none: no public source this app reads lists which module answered where or
/// which PIDs an engine supports.
fn records_for(
    subject: &str,
    vehicle: &VehicleContext,
    shipped: &FeatureCatalog,
    notes: &ForscanNotes,
) -> Vec<Record> {
    let Some(rest) = subject.strip_prefix("feature.") else { return Vec::new() };
    let mut out = Vec::new();
    let about_a_write = subject.ends_with(".written");

    let feature = shipped
        .all()
        .filter(|f| rest == f.id || rest.starts_with(&format!("{}.", f.id)))
        .max_by_key(|f| f.id.len());

    if let Some(f) = feature {
        if f.mapping.is_some() && applies(f, vehicle) {
            let settled = if about_a_write {
                f.write_verification.as_ref().is_some_and(|w| w.is_verified())
            } else {
                f.verification == aim_types::VerificationStatus::Verified
            };
            out.push(if settled {
                Record::Has(SHIPPED)
            } else {
                Record::Mentions(SHIPPED, "confirms what is unverified in")
            });
        }
        for (_, authority) in notes.about(f, vehicle) {
            out.push(note_record(authority));
        }
    } else {
        // A feature the shipped catalogue does not know, named by a note.
        for note in notes.all() {
            let named = note
                .feature
                .as_deref()
                .is_some_and(|id| rest == id || rest.starts_with(&format!("{id}.")));
            if let Some(authority) = named.then(|| note.relevance(vehicle)).flatten() {
                out.push(note_record(authority));
            }
        }
    }
    // What already has it first, so a reader sees the strongest reason.
    out.sort_by_key(|r| matches!(r, Record::Mentions(..)));
    out
}

fn note_record(authority: Authority) -> Record {
    match authority {
        Authority::CommunityThisModel => Record::Has(NOTES),
        _ => Record::Mentions(NOTES, "is recorded for another model in"),
    }
}

fn applies(f: &FeatureDef, vehicle: &VehicleContext) -> bool {
    f.applies_to.matches(vehicle.make.as_deref(), vehicle.year, vehicle.vin.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    const F250_VIN: &str = "1FT7W2BT7KEF78036";

    fn f250() -> VehicleContext {
        VehicleContext {
            make: Some("Ford Motor Company (US, truck)".into()),
            model: Some("F-250".into()),
            year: Some(2019),
            vin: Some(F250_VIN.into()),
        }
    }

    fn finding(subject: &str, outcome: FindingOutcome) -> Finding {
        Finding {
            subject: subject.into(),
            outcome,
            claim: format!("claim about {subject}"),
            evidence: "measured".into(),
            authority: "measured_this_session".into(),
            observed_at: "2026-11-30T00:00:00Z".into(),
            session_id: None,
        }
    }

    fn notes(models: &str, feature: &str) -> ForscanNotes {
        let yaml = format!(
            "notes:\n  - name: n\n    feature: {feature}\n    makes: [Ford]\n    models: [{models}]\n\
             \x20   block: \"726-40-01\"\n    byte: 0\n    mask: 0x01\n    on: 0x01\n    off: 0x00\n\
             \x20   source: a thread\n"
        );
        let mut n = ForscanNotes::default();
        n.extend(ForscanNotes::parse(&yaml, "t.yaml").unwrap());
        n
    }

    /// The auto-lock mapping measured on this truck ships in the app, so a
    /// finding about it is not news to anyone.
    #[test]
    fn what_the_shipped_profile_already_has_is_left_out() {
        let shipped = shipped_features();
        let f = shipped.get("autolock_doors_when_driving").expect("shipped F-250 mapping");
        assert_eq!(f.verification, aim_types::VerificationStatus::Verified);

        let found = [finding("feature.autolock_doors_when_driving", FindingOutcome::Established)];
        let s = sort_out(&found, &f250(), shipped, &ForscanNotes::default());
        assert!(s.offered.is_empty(), "{s:?}");
        assert_eq!(s.already_published[0].source, SHIPPED);
    }

    /// The same bit on a different truck is not covered by a mapping scoped to
    /// one VIN, so it is offered.
    #[test]
    fn a_mapping_scoped_to_another_vin_does_not_cover_this_vehicle() {
        let other = VehicleContext { vin: Some("1FT7W2BT7KEF00001".into()), ..f250() };
        let found = [finding("feature.autolock_doors_when_driving", FindingOutcome::Established)];
        let s = sort_out(&found, &other, shipped_features(), &ForscanNotes::default());
        assert_eq!(s.offered.len(), 1);
        assert!(s.already_published.is_empty());
    }

    #[test]
    fn a_ruled_out_finding_is_always_offered_and_says_what_it_contradicts() {
        let found = [finding("feature.autolock_doors_when_driving", FindingOutcome::RuledOut)];
        let s = sort_out(&found, &f250(), shipped_features(), &ForscanNotes::default());
        assert!(s.already_published.is_empty());
        assert_eq!(s.offered[0].against.as_deref(), Some(&*format!("contradicts {SHIPPED}")));
    }

    #[test]
    fn a_note_for_this_model_covers_a_feature_the_catalogue_does_not_ship() {
        let n = notes("F-250", "mirror_fold_on_lock");
        let found = [
            finding("feature.mirror_fold_on_lock", FindingOutcome::Established),
            finding("feature.mirror_fold_on_lock_extra", FindingOutcome::Established),
        ];
        let s = sort_out(&found, &f250(), &FeatureCatalog::default(), &n);
        assert_eq!(s.already_published.len(), 1);
        assert_eq!(s.already_published[0].source, NOTES);
        assert_eq!(s.offered.len(), 1, "a different id that merely starts the same is not it");
        assert_eq!(s.offered[0].against, None);
    }

    /// Confirming on this model what was written for another is the news.
    #[test]
    fn a_note_for_another_model_is_offered_as_a_confirmation() {
        let n = notes("F-150", "mirror_fold_on_lock");
        let found = [finding("feature.mirror_fold_on_lock", FindingOutcome::Established)];
        let s = sort_out(&found, &f250(), &FeatureCatalog::default(), &n);
        assert!(s.already_published.is_empty());
        assert_eq!(
            s.offered[0].against.as_deref(),
            Some("is recorded for another model in the FORScan community notes")
        );
    }

    /// Module maps, supported PIDs, bus rates: nothing this app reads publishes
    /// them, so they are always offered.
    #[test]
    fn findings_no_public_source_covers_are_offered() {
        let found = [
            finding("module.726.identity", FindingOutcome::Observed),
            finding("bus.secondary.rate", FindingOutcome::Established),
        ];
        let s = sort_out(&found, &f250(), shipped_features(), &notes("F-250", "x"));
        assert_eq!(s.offered.len(), 2);
        assert!(s.offered.iter().all(|o| o.against.is_none()));
    }

    /// A write that read back is news unless the catalogue already holds
    /// verified evidence of writing it.
    #[test]
    fn a_write_is_judged_against_write_evidence_not_the_mapping() {
        let mut c = FeatureCatalog::default();
        c.load_yaml(
            "features:\n  - id: f\n    name: F\n    easy: e\n    technical: t\n    risk: convenience\n\
             \x20   modules: [BCM]\n    verification: verified\n    mapping:\n\
             \x20     kind: data_identifier_bits\n      module: \"726\"\n      did: 0xDE27\n\
             \x20     byte: 0\n      mask: 0x01\n      on: 0x01\n      off: 0x00\n",
            "test",
        )
        .unwrap();
        let found = [
            finding("feature.f.written", FindingOutcome::Observed),
            finding("feature.f", FindingOutcome::Established),
        ];
        let s = sort_out(&found, &f250(), &c, &ForscanNotes::default());
        assert_eq!(s.offered.len(), 1);
        assert_eq!(s.offered[0].finding.subject, "feature.f.written");
        assert_eq!(s.already_published[0].finding.subject, "feature.f");
    }
}
