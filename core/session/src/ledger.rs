//! What is known about each vehicle, kept so that merging loses nothing.
//!
//! # Why a ledger
//!
//! A vehicle's knowledge used to be one row per subject, and a later finding
//! replaced the earlier one. That is right when something changed and wrong
//! when the later look was the poorer one, and nothing recorded which it was.
//! Across two devices it is worse: each has facts the other never saw.
//!
//! So facts are only ever added. Three tables hold them (see migration 9):
//! the facts, when each device saw them, and what was decided about them. All
//! three merge by union, so two devices that exchange them end up the same
//! whatever the order. [`resolve`] works out what to show from the three, and
//! nothing else does.
//!
//! # Who may decide what
//!
//! Rules settle what is plain. The rest is **open**: every fact stays visible
//! until a model or a person says how they fit together. A decision is a row
//! with a reason and can be undone. It can never add a fact, change one, or
//! make a typed note into a measurement.
//!
//! Whether a module takes writes is **not** answered from what is shown. See
//! [`SessionStore::measured_and_holding`].

use crate::store::{storage, Finding, FindingOutcome, SessionStore};
use aim_types::{AimError, AimResult};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The authorities this application writes only for what it measured itself.
const MEASURED: [&str; 2] = ["measured_this_session", "measured_earlier"];

/// Whether `authority` marks a measurement this application took.
pub fn is_measured(authority: &str) -> bool {
    MEASURED.iter().any(|m| authority.trim().eq_ignore_ascii_case(m))
}

/// Subjects where a later measurement can be a poorer look at the same thing
/// rather than a change: how many modules answered, which readings a module
/// offers. The newest does not win these by being newest.
fn depends_on_the_look(subject: &str) -> bool {
    subject == "bus.secondary.modules" || subject.ends_with(".supported_pids")
}

/// How much a look at one of those covered, from the sentence this application
/// writes for it. `None` for words it does not write.
///
/// Read from the words because the words are all that is kept, and safe to
/// because only measurements are read this way and nothing else writes those.
#[derive(Debug, PartialEq, Eq)]
enum Extent {
    /// Modules that answered, on the second bus and on the first.
    Modules(u32, u32),
    /// The readings a module offers.
    Readings(BTreeSet<String>),
}

fn extent(subject: &str, claim: &str) -> Option<Extent> {
    if subject == "bus.secondary.modules" {
        // "28 modules answer on the secondary bus and 12 on the primary."
        let rest = claim.strip_suffix(" on the primary.")?;
        let (second, first) = rest.split_once(" modules answer on the secondary bus and ")?;
        return Some(Extent::Modules(second.parse().ok()?, first.parse().ok()?));
    }
    if subject.ends_with(".supported_pids") {
        // "ECU_7E8 supports mode 01 PIDs 01, 03, 04."
        let (_, list) = claim.strip_suffix('.')?.split_once(" supports mode 01 PIDs ")?;
        let read: BTreeSet<String> =
            list.split([',', ' ']).filter(|p| !p.is_empty()).map(String::from).collect();
        let all_hex = read.iter().all(|p| u8::from_str_radix(p, 16).is_ok());
        return (all_hex && !read.is_empty()).then_some(Extent::Readings(read));
    }
    None
}

impl Extent {
    /// Whether this look covered everything the other one did.
    fn covers(&self, other: &Extent) -> bool {
        match (self, other) {
            (Extent::Modules(a, b), Extent::Modules(c, d)) => a >= c && b >= d,
            (Extent::Readings(a), Extent::Readings(b)) => a.is_superset(b),
            _ => false,
        }
    }
}

/// The id of a fact: a digest of everything that makes it that fact.
///
/// Not when or where it was seen. Those are sightings, and the point of the id
/// is that two devices that found the same thing agree on it unasked.
pub fn fact_id(vin: &str, f: &Finding) -> String {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    // One name for both measured authorities: "earlier" is about when.
    let authority =
        if is_measured(&f.authority) { "measured" } else { f.authority.as_str() }.to_string();
    for part in [
        &vin.trim().to_ascii_uppercase(),
        &f.subject,
        f.outcome.as_str(),
        &f.claim,
        &f.evidence,
        &authority,
    ] {
        // Length first, so no two different sets of parts read the same.
        ctx.update(&(part.len() as u64).to_be_bytes());
        ctx.update(part.as_bytes());
    }
    ctx.finish().as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// One device's sightings of a fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sighting {
    /// The device, or empty for what predates device names.
    pub device_id: String,
    /// What it calls itself, when it has said.
    pub device: Option<String>,
    /// When it first saw this.
    pub first_seen_at: String,
    /// When it last saw this.
    pub last_seen_at: String,
}

/// A fact, with everywhere it was seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// See [`fact_id`].
    pub id: String,
    /// The fact. `observed_at` is when it was last seen on any device, and
    /// `session_id` the session that was in.
    #[serde(flatten)]
    pub finding: Finding,
    /// When it was first seen on any device.
    pub first_seen_at: String,
    /// Whether this application measured it, rather than somebody saying it.
    pub measured: bool,
    /// Which devices saw it.
    pub sightings: Vec<Sighting>,
}

/// What was decided about some facts on one subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// The facts say one thing in different words. The first is shown.
    Same,
    /// It was one thing and is now another. The first is how it is now.
    Changed,
    /// The first covers more of the same thing than the others do.
    Fuller,
    /// All of them hold, each under its own condition.
    Both,
    /// They cannot all be right, and only a person or the car can say.
    Contradiction,
    /// Not decidable from what is recorded. All stay shown.
    Unsure,
    /// A person chose the first over the others.
    Keep,
    /// A person took these out of view.
    Hide,
    /// Takes back the decision in `target`.
    Undo,
}

impl Action {
    /// Its name in the database and the API.
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Same => "same",
            Action::Changed => "changed",
            Action::Fuller => "fuller",
            Action::Both => "both",
            Action::Contradiction => "contradiction",
            Action::Unsure => "unsure",
            Action::Keep => "keep",
            Action::Hide => "hide",
            Action::Undo => "undo",
        }
    }

    /// The action with this name. `None` for one a newer app wrote, which is
    /// then left out rather than guessed at.
    pub fn parse(s: &str) -> Option<Action> {
        [
            Action::Same,
            Action::Changed,
            Action::Fuller,
            Action::Both,
            Action::Contradiction,
            Action::Unsure,
            Action::Keep,
            Action::Hide,
            Action::Undo,
        ]
        .into_iter()
        .find(|a| a.as_str() == s)
    }

    /// Whether it shows its first fact over the rest.
    fn shows_the_first(&self) -> bool {
        matches!(self, Action::Same | Action::Changed | Action::Fuller | Action::Keep)
    }
}

/// Who decides when a person does.
pub const PERSON: &str = "person";

/// One entry in the log of decisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// Unique to this decision.
    pub id: String,
    /// The subject its facts are about.
    pub subject: String,
    /// What was decided.
    pub action: Action,
    /// The facts it is about. Where one is shown over the others, it is first.
    pub facts: Vec<String>,
    /// The condition each fact holds under, by fact id.
    pub notes: BTreeMap<String, String>,
    /// Why, in a sentence a person can check.
    pub reason: String,
    /// [`PERSON`], or `model:` and the model's name.
    pub decided_by: String,
    /// When.
    pub decided_at: String,
    /// The decision an [`Action::Undo`] takes back.
    pub target: Option<String>,
}

impl Decision {
    fn by_a_person(&self) -> bool {
        self.decided_by == PERSON
    }
}

/// How settled a subject is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// What is shown is what is known.
    Settled,
    /// More than one fact, and nobody has said how they fit together.
    Open,
    /// They contradict each other, and it is waiting for a person.
    Asking,
    /// Looked at, and not decidable from what is recorded.
    Unsure,
}

/// A fact that is shown, and the condition it holds under when there is one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownFact {
    /// The fact.
    #[serde(flatten)]
    pub fact: Fact,
    /// When it holds, for facts that are both true.
    pub condition: Option<String>,
}

/// A fact that is kept and not shown first, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierFact {
    /// The fact.
    #[serde(flatten)]
    pub fact: Fact,
    /// Why another is shown instead.
    pub why: String,
    /// The decision behind it, to undo it by. `None` where a rule did it.
    pub decision: Option<String>,
}

/// Everything known about one subject on one vehicle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectView {
    /// What it is about.
    pub subject: String,
    /// How settled it is.
    pub standing: Standing,
    /// What to show, newest first.
    pub shown: Vec<ShownFact>,
    /// What is kept behind it.
    pub earlier: Vec<EarlierFact>,
    /// What a person took out of view.
    pub hidden: Vec<EarlierFact>,
    /// The latest decision in force about what is shown.
    pub decision: Option<Decision>,
}

/// Words compared without case, spacing or a final full stop.
fn same_words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.').to_lowercase()
}

/// A moment, comparable. RFC 3339 texts are not: they carry offsets and
/// fractions. One that cannot be read counts as the oldest there is.
fn moment(s: &str) -> i128 {
    aim_types::Timestamp::parse_rfc3339(s).map(|t| t.0.unix_timestamp_nanos()).unwrap_or(0)
}

/// Best representative first: measured before said, then the latest seen, then
/// by id so that two devices never order a tie differently.
fn best_first(a: &Fact, b: &Fact) -> std::cmp::Ordering {
    b.measured
        .cmp(&a.measured)
        .then_with(|| moment(&b.finding.observed_at).cmp(&moment(&a.finding.observed_at)))
        .then_with(|| a.id.cmp(&b.id))
}

/// Why a fact is not shown first.
#[derive(Clone)]
struct Behind {
    why: String,
    decision: Option<String>,
}

/// Work out what to show for one subject.
///
/// Pure, and independent of the order either slice is in: two devices holding
/// the same rows show the same thing.
pub fn resolve(subject: &str, facts: &[Fact], decisions: &[Decision]) -> SubjectView {
    let undone: BTreeSet<&str> = decisions
        .iter()
        .filter(|d| d.action == Action::Undo)
        .filter_map(|d| d.target.as_deref())
        .collect();
    let mut in_force: Vec<&Decision> = decisions
        .iter()
        .filter(|d| d.action != Action::Undo && !undone.contains(d.id.as_str()))
        .collect();
    // A person's word is applied last, so no model's decision, made later on
    // another device, overrides it.
    in_force.sort_by(|a, b| {
        a.by_a_person()
            .cmp(&b.by_a_person())
            .then_with(|| moment(&a.decided_at).cmp(&moment(&b.decided_at)))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut hidden: BTreeMap<&str, Behind> = BTreeMap::new();
    for d in in_force.iter().filter(|d| d.action == Action::Hide) {
        for id in &d.facts {
            hidden.insert(id, Behind { why: d.reason.clone(), decision: Some(d.id.clone()) });
        }
    }

    let mut live: Vec<&Fact> =
        facts.iter().filter(|f| !hidden.contains_key(f.id.as_str())).collect();
    live.sort_by(|a, b| best_first(a, b));

    let mut behind: BTreeMap<&str, Behind> = BTreeMap::new();

    // The same words are the same fact, whatever evidence each came with. One
    // stands for all of them from here on, in what was decided as well: a
    // decision about one wording is about the fact.
    let mut said: BTreeMap<(&'static str, String), &Fact> = BTreeMap::new();
    let mut stands_for: BTreeMap<&str, &Fact> = BTreeMap::new();
    for f in &live {
        let key = (f.finding.outcome.as_str(), same_words(&f.finding.claim));
        let one = *said.entry(key).or_insert(f);
        stands_for.insert(&f.id, one);
    }
    let distinct: Vec<&Fact> = said.into_values().collect();

    // A plain current state: the newest measurement is how it is now.
    if !depends_on_the_look(subject) {
        let mut measured: Vec<&Fact> = distinct.iter().filter(|f| f.measured).copied().collect();
        measured.sort_by(|a, b| best_first(a, b));
        let one_outcome = measured.windows(2).all(|w| w[0].finding.outcome == w[1].finding.outcome);
        if one_outcome || subject.ends_with(".write_gate") {
            for f in measured.iter().skip(1) {
                let why = "Measured again since, with a different result.".to_string();
                behind.insert(&f.id, Behind { why, decision: None });
            }
        }
    }

    // A look that covers all of another one is the fuller, whichever was
    // first. A weak adapter's count does not replace a good one's.
    if depends_on_the_look(subject) {
        let looks: Vec<(&Fact, Extent)> = distinct
            .iter()
            .filter(|f| f.measured)
            .filter_map(|f| Some((*f, extent(subject, &f.finding.claim)?)))
            .collect();
        for (f, seen) in &looks {
            let fuller = looks.iter().find(|(o, all)| {
                // Of two that saw the same, the later one stands.
                o.id != f.id
                    && all.covers(seen)
                    && (!seen.covers(all) || best_first(o, f) == std::cmp::Ordering::Less)
            });
            if let Some((o, _)) = fuller {
                let later = moment(&f.finding.observed_at) > moment(&o.finding.observed_at);
                let why = match later {
                    true => "A later look that reached less.",
                    false => "An earlier look that reached less.",
                };
                behind.insert(&f.id, Behind { why: why.into(), decision: None });
            }
        }
    }

    // Each decision about what is shown, with its facts as they stand now.
    let decided: Vec<(&Decision, Vec<&Fact>)> = in_force
        .iter()
        .filter(|d| d.action != Action::Hide)
        .map(|d| {
            let mut here: Vec<&Fact> = Vec::new();
            for f in d.facts.iter().filter_map(|id| stands_for.get(id.as_str())) {
                if !here.iter().any(|h| h.id == f.id) {
                    here.push(f);
                }
            }
            (*d, here)
        })
        .collect();
    let mut conditions: BTreeMap<&str, String> = BTreeMap::new();
    for (d, here) in &decided {
        if d.action.shows_the_first() {
            // The fact it puts first has to still be there to be shown.
            let Some(first) = d.facts.first().and_then(|id| stands_for.get(id.as_str())) else {
                continue;
            };
            // "It changed" stops being true once the old state is seen again.
            let since = moment(&first.finding.observed_at);
            if d.action == Action::Changed
                && here.iter().any(|f| moment(&f.finding.observed_at) > since)
            {
                continue;
            }
            behind.remove(first.id.as_str());
            for f in here.iter().filter(|f| f.id != first.id) {
                conditions.remove(f.id.as_str());
                let decision = Some(d.id.clone());
                behind.insert(&f.id, Behind { why: d.reason.clone(), decision });
            }
        } else {
            for f in here {
                behind.remove(f.id.as_str());
            }
            for (id, note) in d.notes.iter().filter(|(_, n)| !n.trim().is_empty()) {
                if let Some(f) = stands_for.get(id.as_str()) {
                    conditions.insert(&f.id, note.clone());
                }
            }
        }
    }

    let mut shown: Vec<&Fact> =
        distinct.iter().filter(|f| !behind.contains_key(f.id.as_str())).copied().collect();
    shown.sort_by(|a, b| {
        moment(&b.finding.observed_at)
            .cmp(&moment(&a.finding.observed_at))
            .then_with(|| best_first(a, b))
    });

    // The latest decision that speaks for everything in view.
    let about_all = decided
        .iter()
        .rev()
        .find(|(_, here)| {
            !shown.is_empty() && shown.iter().all(|f| here.iter().any(|h| h.id == f.id))
        })
        .map(|(d, _)| *d);
    let standing = if shown.len() <= 1 {
        Standing::Settled
    } else {
        match about_all.map(|d| d.action) {
            Some(Action::Both) => Standing::Settled,
            Some(Action::Contradiction) => Standing::Asking,
            Some(Action::Unsure) => Standing::Unsure,
            _ => Standing::Open,
        }
    };

    // The other wordings are kept in view of anybody who looks behind.
    for f in &live {
        if stands_for[f.id.as_str()].id != f.id {
            let why = "Says the same thing.".to_string();
            behind.insert(&f.id, Behind { why, decision: None });
        }
    }

    let earlier = |map: &BTreeMap<&str, Behind>| {
        let mut out: Vec<EarlierFact> = facts
            .iter()
            .filter_map(|f| {
                map.get(f.id.as_str()).map(|b| EarlierFact {
                    fact: f.clone(),
                    why: b.why.clone(),
                    decision: b.decision.clone(),
                })
            })
            .collect();
        out.sort_by(|a, b| {
            moment(&b.fact.finding.observed_at)
                .cmp(&moment(&a.fact.finding.observed_at))
                .then_with(|| a.fact.id.cmp(&b.fact.id))
        });
        out
    };

    SubjectView {
        subject: subject.to_string(),
        standing,
        earlier: earlier(&behind),
        hidden: earlier(&hidden),
        decision: about_all.cloned(),
        shown: shown
            .into_iter()
            .map(|f| ShownFact {
                fact: f.clone(),
                condition: conditions.get(f.id.as_str()).cloned(),
            })
            .collect(),
    }
}

// ---------------------------------------------------------------- storage

/// Move what `vehicle_knowledge` held into the ledger, and drop it.
pub(crate) fn adopt_vehicle_knowledge(tx: &Transaction<'_>) -> AimResult<()> {
    let rows: Vec<(String, Finding)> = {
        let mut stmt = tx
            .prepare(
                "SELECT vin, subject, outcome, claim, evidence, authority, observed_at, session_id
                 FROM vehicle_knowledge",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Finding {
                        subject: r.get(1)?,
                        outcome: FindingOutcome::parse(&r.get::<_, String>(2)?),
                        claim: r.get(3)?,
                        evidence: r.get(4)?,
                        authority: r.get(5)?,
                        observed_at: r.get(6)?,
                        session_id: r.get(7)?,
                    },
                ))
            })
            .map_err(storage)?;
        rows.collect::<Result<_, _>>().map_err(storage)?
    };
    for (vin, finding) in &rows {
        add(tx, vin, finding, "")?;
    }
    tx.execute_batch("DROP TABLE vehicle_knowledge;").map_err(storage)
}

/// Add a fact, or note that it was seen again.
fn add(conn: &Connection, vin: &str, f: &Finding, device: &str) -> AimResult<String> {
    let id = fact_id(vin, f);
    conn.execute(
        "INSERT OR IGNORE INTO knowledge_facts
             (id, vin, subject, outcome, claim, evidence, authority)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            vin.trim().to_ascii_uppercase(),
            f.subject,
            f.outcome.as_str(),
            f.claim,
            f.evidence,
            f.authority,
        ],
    )
    .map_err(storage)?;
    conn.execute(
        "INSERT INTO knowledge_sightings
             (fact_id, device_id, first_seen_at, last_seen_at, session_id)
         VALUES (?1, ?2, ?3, ?3, ?4)
         ON CONFLICT(fact_id, device_id) DO UPDATE SET
             first_seen_at = CASE
                 WHEN julianday(excluded.first_seen_at) < julianday(first_seen_at)
                 THEN excluded.first_seen_at ELSE first_seen_at END,
             session_id = CASE
                 WHEN julianday(excluded.last_seen_at) >= julianday(last_seen_at)
                 THEN excluded.session_id ELSE session_id END,
             last_seen_at = CASE
                 WHEN julianday(excluded.last_seen_at) >= julianday(last_seen_at)
                 THEN excluded.last_seen_at ELSE last_seen_at END",
        params![id, device, f.observed_at, f.session_id],
    )
    .map_err(storage)?;
    Ok(id)
}

/// Every fact about a vehicle, by subject.
fn facts_of(conn: &Connection, vin: &str) -> AimResult<BTreeMap<String, Vec<Fact>>> {
    let mut stmt = conn
        .prepare(
            "SELECT f.id, f.subject, f.outcome, f.claim, f.evidence, f.authority,
                    s.device_id, d.name, s.first_seen_at, s.last_seen_at, s.session_id
             FROM knowledge_facts f
             JOIN knowledge_sightings s ON s.fact_id = f.id
             LEFT JOIN devices d ON d.id = s.device_id
             WHERE f.vin = ?1
             ORDER BY f.id, s.device_id",
        )
        .map_err(storage)?;
    let mut rows = stmt.query(params![vin.trim().to_ascii_uppercase()]).map_err(storage)?;
    let mut facts: BTreeMap<String, Fact> = BTreeMap::new();
    while let Some(r) = rows.next().map_err(storage)? {
        let read = || -> rusqlite::Result<(String, Fact)> {
            let sighting = Sighting {
                device_id: r.get(6)?,
                device: r.get(7)?,
                first_seen_at: r.get(8)?,
                last_seen_at: r.get(9)?,
            };
            let authority: String = r.get(5)?;
            Ok((
                r.get(0)?,
                Fact {
                    id: r.get(0)?,
                    measured: is_measured(&authority),
                    first_seen_at: sighting.first_seen_at.clone(),
                    finding: Finding {
                        subject: r.get(1)?,
                        outcome: FindingOutcome::parse(&r.get::<_, String>(2)?),
                        claim: r.get(3)?,
                        evidence: r.get(4)?,
                        authority,
                        observed_at: sighting.last_seen_at.clone(),
                        session_id: r.get(10)?,
                    },
                    sightings: vec![sighting],
                },
            ))
        };
        let (id, fact) = read().map_err(storage)?;
        match facts.get_mut(&id) {
            None => {
                facts.insert(id, fact);
            }
            Some(known) => {
                if moment(&fact.finding.observed_at) > moment(&known.finding.observed_at) {
                    known.finding.observed_at = fact.finding.observed_at;
                    known.finding.session_id = fact.finding.session_id;
                }
                if moment(&fact.first_seen_at) < moment(&known.first_seen_at) {
                    known.first_seen_at = fact.first_seen_at;
                }
                known.sightings.extend(fact.sightings);
            }
        }
    }
    let mut by_subject: BTreeMap<String, Vec<Fact>> = BTreeMap::new();
    for f in facts.into_values() {
        by_subject.entry(f.finding.subject.clone()).or_default().push(f);
    }
    Ok(by_subject)
}

/// Every decision about a vehicle, by subject.
fn decisions_of(conn: &Connection, vin: &str) -> AimResult<BTreeMap<String, Vec<Decision>>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, subject, action, facts, notes, reason, decided_by, decided_at, target
             FROM knowledge_decisions WHERE vin = ?1 ORDER BY id",
        )
        .map_err(storage)?;
    let mut rows = stmt.query(params![vin.trim().to_ascii_uppercase()]).map_err(storage)?;
    let mut out: BTreeMap<String, Vec<Decision>> = BTreeMap::new();
    while let Some(r) = rows.next().map_err(storage)? {
        let action: String = r.get(2).map_err(storage)?;
        let facts: String = r.get(3).map_err(storage)?;
        let notes: String = r.get(4).map_err(storage)?;
        // One this build cannot read decides nothing here. The facts it was
        // about are all still shown, which is the safe way to be wrong.
        let (Some(action), Ok(facts)) = (Action::parse(&action), serde_json::from_str(&facts))
        else {
            continue;
        };
        let read = || -> rusqlite::Result<Decision> {
            Ok(Decision {
                id: r.get(0)?,
                subject: r.get(1)?,
                action,
                facts,
                notes: serde_json::from_str(&notes).unwrap_or_default(),
                reason: r.get(5)?,
                decided_by: r.get(6)?,
                decided_at: r.get(7)?,
                target: r.get(8)?,
            })
        };
        let d = read().map_err(storage)?;
        out.entry(d.subject.clone()).or_default().push(d);
    }
    Ok(out)
}

/// A decision about to be recorded.
#[derive(Debug, Clone)]
pub struct NewDecision {
    /// The subject the facts are about.
    pub subject: String,
    /// What was decided.
    pub action: Action,
    /// The facts, the one to show first where there is one.
    pub facts: Vec<String>,
    /// Conditions, by fact id.
    pub notes: BTreeMap<String, String>,
    /// Why.
    pub reason: String,
    /// [`PERSON`], or `model:` and a name.
    pub decided_by: String,
}

impl SessionStore {
    /// Record something established about a vehicle.
    ///
    /// Nothing is replaced. The same fact seen again moves the time it was
    /// last seen; a different one on the same subject is kept beside it, and
    /// [`resolve`] works out which to show.
    pub fn record_finding(&self, vin: &str, finding: &Finding) -> AimResult<()> {
        let device = self.device_id();
        add(&*self.lock()?, vin, finding, &device).map(|_| ())
    }

    /// Everything known about one vehicle, by subject, with what is kept
    /// behind it.
    pub fn ledger(&self, vin: &str) -> AimResult<Vec<SubjectView>> {
        let (facts, mut decisions) = {
            let conn = self.lock()?;
            (facts_of(&conn, vin)?, decisions_of(&conn, vin)?)
        };
        Ok(facts
            .into_iter()
            .map(|(subject, facts)| {
                resolve(&subject, &facts, &decisions.remove(&subject).unwrap_or_default())
            })
            .collect())
    }

    /// What is shown about one vehicle, newest first.
    ///
    /// Usually one finding per subject. More when they are all true, or when
    /// nobody has settled which is.
    pub fn knowledge(&self, vin: &str) -> AimResult<Vec<Finding>> {
        let mut out: Vec<Finding> = self
            .ledger(vin)?
            .into_iter()
            .flat_map(|v| v.shown)
            .map(|s| {
                let mut f = s.fact.finding;
                if let Some(when) = s.condition {
                    f.claim = format!("{} (when: {when})", f.claim);
                }
                f
            })
            .collect();
        out.sort_by_key(|f| std::cmp::Reverse(moment(&f.observed_at)));
        Ok(out)
    }

    /// Which vehicles anything is known about, and on how many subjects.
    ///
    /// The list a garage needs: six trucks, six sets of findings, nothing
    /// leaking between them.
    pub fn vehicles_with_knowledge(&self) -> AimResult<Vec<(String, usize)>> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT f.vin, COUNT(DISTINCT f.subject)
                 FROM knowledge_facts f JOIN knowledge_sightings s ON s.fact_id = f.id
                 GROUP BY f.vin ORDER BY MAX(julianday(s.last_seen_at)) DESC, f.vin",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))
            .map_err(storage)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(storage)
    }

    /// Subjects this device itself measured to hold, and that nothing newer
    /// has measured not to.
    ///
    /// For deciding whether a module takes writes, and so deliberately
    /// narrower than what is shown:
    ///
    /// - only measurements **this device** took. One that arrived in a synced
    ///   file is shown like any other and never opens anything: a file in a
    ///   cloud folder must not be able to say a write is safe;
    /// - a newer measurement from **any** device that says otherwise closes it;
    /// - no decision, a model's or a person's, can open it. Hiding the fact
    ///   closes it.
    pub fn measured_and_holding(&self, vin: &str) -> AimResult<Vec<String>> {
        let me = self.device_id();
        let mut out = Vec::new();
        let (facts, decisions) = {
            let conn = self.lock()?;
            (facts_of(&conn, vin)?, decisions_of(&conn, vin)?)
        };
        for (subject, facts) in facts {
            let view = resolve(
                &subject,
                &facts,
                decisions.get(&subject).map(Vec::as_slice).unwrap_or_default(),
            );
            let hidden: BTreeSet<&str> = view.hidden.iter().map(|h| h.fact.id.as_str()).collect();
            let holds = |f: &Fact| {
                f.finding.outcome == FindingOutcome::Established && !hidden.contains(f.id.as_str())
            };
            // Newest as `seen` tells it; on a tie, the one that does not hold.
            let newest = |seen: &dyn Fn(&Fact) -> Option<i128>| {
                facts
                    .iter()
                    .filter(|f| f.measured)
                    .filter_map(|f| Some((seen(f)?, !holds(f), f)))
                    .max_by_key(|(at, against, _)| (*at, *against))
                    .map(|(_, _, f)| f)
            };
            let here = newest(&|f| {
                f.sightings
                    .iter()
                    .filter(|s| s.device_id.is_empty() || s.device_id == me)
                    .map(|s| moment(&s.last_seen_at))
                    .max()
            });
            let anywhere = newest(&|f| Some(moment(&f.finding.observed_at)));
            if here.is_some_and(holds) && anywhere.is_some_and(holds) {
                out.push(subject);
            }
        }
        Ok(out)
    }

    /// Record a decision about facts, and return its id.
    ///
    /// Refused unless every fact exists and is about this vehicle and subject.
    /// Whether the decision is a sensible one is the caller's to check.
    pub fn decide(&self, vin: &str, new: &NewDecision) -> AimResult<String> {
        if new.reason.trim().is_empty() {
            return Err(AimError::bad_request("a decision about a fact needs a reason"));
        }
        if new.facts.is_empty() || new.action == Action::Undo {
            return Err(AimError::bad_request("a decision has to be about at least one fact"));
        }
        let vin = vin.trim().to_ascii_uppercase();
        let device = self.device_id();
        let conn = self.lock()?;
        for id in &new.facts {
            let known: bool = conn
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM knowledge_facts
                                    WHERE id = ?1 AND vin = ?2 AND subject = ?3)",
                    params![id, vin, new.subject],
                    |r| r.get(0),
                )
                .map_err(storage)?;
            if !known {
                return Err(AimError::not_found(format!(
                    "no fact {id} about {} on this vehicle",
                    new.subject
                )));
            }
        }
        write_decision(&conn, &vin, new, None, &device)
    }

    /// Take back a decision, and return the undo's own id. The facts it was
    /// about go back to how they stood without it.
    pub fn undo_decision(&self, id: &str, reason: &str) -> AimResult<String> {
        let device = self.device_id();
        let conn = self.lock()?;
        let found: Option<(String, String, String, String)> = conn
            .query_row(
                "SELECT vin, subject, facts, action FROM knowledge_decisions WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(storage)?;
        let Some((vin, subject, facts, action)) = found else {
            return Err(AimError::not_found(format!("no decision {id}")));
        };
        if action == Action::Undo.as_str() {
            return Err(AimError::bad_request("an undo cannot be undone; decide again instead"));
        }
        let new = NewDecision {
            subject,
            action: Action::Undo,
            facts: serde_json::from_str(&facts).unwrap_or_default(),
            notes: BTreeMap::new(),
            reason: reason.to_string(),
            decided_by: PERSON.into(),
        };
        write_decision(&conn, &vin, &new, Some(id), &device)
    }

    /// Every device that has said what it is called, by id.
    pub fn devices(&self) -> AimResult<Vec<(String, String)>> {
        let conn = self.lock()?;
        let mut stmt =
            conn.prepare("SELECT id, name FROM devices ORDER BY name, id").map_err(storage)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(storage)?;
        rows.collect::<Result<_, _>>().map_err(storage)
    }
}

fn write_decision(
    conn: &Connection,
    vin: &str,
    new: &NewDecision,
    target: Option<&str>,
    device: &str,
) -> AimResult<String> {
    let json = |v: serde_json::Result<String>| {
        v.map_err(|e| AimError::new(aim_types::ErrorCode::StorageError, e.to_string()))
    };
    // Session ids are random and unique, which is all this needs to be.
    let id = aim_types::SessionId::new().to_string().replacen("ses_", "dec_", 1);
    conn.execute(
        "INSERT INTO knowledge_decisions
             (id, vin, subject, action, facts, notes, reason, decided_by, decided_at,
              device_id, target)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            vin,
            new.subject,
            new.action.as_str(),
            json(serde_json::to_string(&new.facts))?,
            json(serde_json::to_string(&new.notes))?,
            new.reason.trim(),
            new.decided_by,
            aim_types::now().to_rfc3339(),
            device,
            target,
        ],
    )
    .map_err(storage)?;
    Ok(id)
}
