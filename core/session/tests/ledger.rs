//! Two devices that know different things about one car end up knowing all of
//! it, in whatever order they find out, and nothing a file says can open a
//! module to writes.

use aim_session::{
    Action, Finding, FindingOutcome, HandledFile, NewDecision, SessionStore, Standing, SubjectView,
};
use aim_types::{EventKind, Timestamp, Vehicle, VehicleId};
use std::collections::BTreeMap;
use std::path::PathBuf;

const VIN: &str = "1FT7W2BT6KEC00001";
const MODULES: &str = "bus.secondary.modules";
const GATE: &str = "module.726.write_gate";

struct Devices {
    dir: tempfile::TempDir,
    phone: SessionStore,
    desk: SessionStore,
    files: std::cell::Cell<u32>,
}

impl Devices {
    fn new() -> Devices {
        let dir = tempfile::tempdir().unwrap();
        let phone = SessionStore::open(dir.path().join("phone.sqlite")).unwrap();
        let desk = SessionStore::open(dir.path().join("desk.sqlite")).unwrap();
        phone.set_device("dev_phone", "Pixel 9").unwrap();
        desk.set_device("dev_desk", "Garage laptop").unwrap();
        Devices { dir, phone, desk, files: 0.into() }
    }

    fn file(&self) -> PathBuf {
        self.files.set(self.files.get() + 1);
        self.dir.path().join(format!("part-{}.sqlite", self.files.get()))
    }

    /// `to` takes in everything `from` knows, as a sync does.
    fn send(&self, from: &SessionStore, to: &SessionStore) -> aim_session::ImportSummary {
        let file = self.file();
        from.export_knowledge(&file).unwrap();
        to.import_synced(&file).unwrap()
    }

    fn both_ways(&self) {
        self.send(&self.phone, &self.desk);
        self.send(&self.desk, &self.phone);
    }
}

fn fact(subject: &str, outcome: FindingOutcome, claim: &str, who: &str, at: &str) -> Finding {
    Finding {
        subject: subject.into(),
        outcome,
        claim: claim.into(),
        evidence: "test".into(),
        authority: who.into(),
        observed_at: at.into(),
        session_id: None,
    }
}

fn measured(subject: &str, claim: &str, at: &str) -> Finding {
    fact(subject, FindingOutcome::Observed, claim, "measured_this_session", at)
}

fn view(store: &SessionStore, subject: &str) -> SubjectView {
    store.ledger(VIN).unwrap().into_iter().find(|v| v.subject == subject).expect("the subject")
}

fn claims(v: &SubjectView) -> Vec<&str> {
    v.shown.iter().map(|s| s.fact.finding.claim.as_str()).collect()
}

fn decide(store: &SessionStore, v: &SubjectView, action: Action, first: &str, by: &str) -> String {
    let mut facts: Vec<String> = v.shown.iter().map(|s| s.fact.id.clone()).collect();
    facts.sort_by_key(|id| {
        v.shown.iter().find(|s| &s.fact.id == id).unwrap().fact.finding.claim != first
    });
    store
        .decide(
            VIN,
            &NewDecision {
                subject: v.subject.clone(),
                action,
                facts,
                notes: BTreeMap::new(),
                reason: "because".into(),
                decided_by: by.into(),
            },
        )
        .unwrap()
}

/// The case this was built for: a poorer look, later, on the other device.
#[test]
fn a_poorer_look_later_does_not_erase_the_better_one() {
    let d = Devices::new();
    d.desk.record_finding(VIN, &measured(MODULES, "40 modules", "2026-12-01T10:00:00Z")).unwrap();
    d.phone.record_finding(VIN, &measured(MODULES, "12 modules", "2026-12-20T10:00:00Z")).unwrap();
    d.both_ways();

    for store in [&d.phone, &d.desk] {
        let v = view(store, MODULES);
        assert_eq!(claims(&v), ["12 modules", "40 modules"], "both stay in view");
        assert_eq!(v.standing, Standing::Open);
    }

    // A model says which look was the fuller. The other is kept behind it.
    let v = view(&d.phone, MODULES);
    let id = decide(&d.phone, &v, Action::Fuller, "40 modules", "model:test");
    d.both_ways();
    for store in [&d.phone, &d.desk] {
        let v = view(store, MODULES);
        assert_eq!(claims(&v), ["40 modules"]);
        assert_eq!(v.standing, Standing::Settled);
        assert_eq!(v.earlier.len(), 1);
        assert_eq!(v.earlier[0].why, "because");
        assert_eq!(v.earlier[0].decision.as_deref(), Some(id.as_str()));
    }

    // The weak adapter counts twelve again next week. That is the same fact,
    // already judged, and does not reopen anything.
    d.phone.record_finding(VIN, &measured(MODULES, "12 modules", "2026-12-27T10:00:00Z")).unwrap();
    assert_eq!(claims(&view(&d.phone, MODULES)), ["40 modules"]);

    // Undone on one device, undone on both.
    d.desk.undo_decision(&id, "that was wrong").unwrap();
    d.both_ways();
    assert_eq!(view(&d.phone, MODULES).standing, Standing::Open);
    assert_eq!(view(&d.desk, MODULES), view(&d.phone, MODULES));
}

/// The same case in the words the app writes. No model is needed for it, which
/// matters: one that was asked said the car had lost nineteen modules.
#[test]
fn a_fuller_look_stands_by_rule_whichever_came_first() {
    let store = SessionStore::open_in_memory().unwrap();
    let say =
        |b: u32, a: u32| format!("{b} modules answer on the secondary bus and {a} on the primary.");
    store.record_finding(VIN, &measured(MODULES, &say(28, 12), "2026-12-01T10:00:00Z")).unwrap();
    store.record_finding(VIN, &measured(MODULES, &say(9, 3), "2026-12-20T10:00:00Z")).unwrap();
    let v = view(&store, MODULES);
    assert_eq!((claims(&v), v.standing), (vec![say(28, 12).as_str()], Standing::Settled));
    assert_eq!(v.earlier[0].why, "A later look that reached less.");

    // More on one bus and fewer on the other is not plainly either.
    store.record_finding(VIN, &measured(MODULES, &say(30, 8), "2026-12-21T10:00:00Z")).unwrap();
    let v = view(&store, MODULES);
    assert_eq!((v.shown.len(), v.standing), (2, Standing::Open));

    let s = "module.ECU_7E8.supported_pids";
    let say = |l: &str| format!("ECU_7E8 supports mode 01 PIDs {l}.");
    store.record_finding(VIN, &measured(s, &say("01, 03, 0C"), "2026-12-01T10:00:00Z")).unwrap();
    store.record_finding(VIN, &measured(s, &say("01, 0C"), "2026-12-20T10:00:00Z")).unwrap();
    assert_eq!(claims(&view(&store, s)), [say("01, 03, 0C")]);
    store.record_finding(VIN, &measured(s, &say("01, 0D"), "2026-12-21T10:00:00Z")).unwrap();
    assert_eq!(view(&store, s).standing, Standing::Open);
}

/// Something that changed: the newest measurement is how it is now, and what
/// it was before is still there.
#[test]
fn a_changed_state_shows_the_newest_and_keeps_the_rest() {
    let d = Devices::new();
    let s = "module.7E0.calibration";
    d.desk.record_finding(VIN, &measured(s, "calibration A", "2026-11-01T10:00:00Z")).unwrap();
    d.phone.record_finding(VIN, &measured(s, "calibration B", "2026-12-01T10:00:00Z")).unwrap();
    d.both_ways();
    let v = view(&d.desk, s);
    assert_eq!((claims(&v), v.standing), (vec!["calibration B"], Standing::Settled));
    assert_eq!(v.earlier[0].fact.finding.claim, "calibration A");
    assert_eq!(v.earlier[0].fact.sightings[0].device.as_deref(), Some("Garage laptop"));

    // Put back to how it was: seen again, so it is the newest again.
    d.desk.record_finding(VIN, &measured(s, "calibration A", "2026-12-10T10:00:00Z")).unwrap();
    assert_eq!(claims(&view(&d.desk, s)), ["calibration A"]);
}

/// The complaint that started this: a typed note must not replace a reading.
#[test]
fn a_typed_note_stands_beside_a_measurement_and_never_replaces_it() {
    let d = Devices::new();
    let s = "bus.secondary.rate";
    d.desk.record_finding(VIN, &measured(s, "500 kbit/s", "2026-12-01T10:00:00Z")).unwrap();
    d.phone
        .record_finding(
            VIN,
            &fact(
                s,
                FindingOutcome::Observed,
                "125 kbit/s",
                "user_statement",
                "2026-12-20T10:00:00Z",
            ),
        )
        .unwrap();
    d.both_ways();
    let v = view(&d.desk, s);
    assert_eq!(v.shown.len(), 2);
    assert_eq!(v.standing, Standing::Open);
    assert_eq!(v.shown.iter().filter(|f| f.fact.measured).count(), 1);
}

/// The same thing found on both is one fact that both devices saw.
#[test]
fn the_same_fact_on_two_devices_is_one_fact() {
    let d = Devices::new();
    let s = "bus.primary.protocol";
    d.desk.record_finding(VIN, &measured(s, "CAN 11/500", "2026-12-01T10:00:00Z")).unwrap();
    d.phone.record_finding(VIN, &measured(s, "CAN 11/500", "2026-12-20T10:00:00+01:00")).unwrap();
    d.both_ways();
    let v = view(&d.desk, s);
    assert_eq!((v.shown.len(), v.earlier.len()), (1, 0));
    let f = &v.shown[0].fact;
    assert_eq!(f.sightings.len(), 2);
    assert_eq!(f.first_seen_at, "2026-12-01T10:00:00Z");
    assert_eq!(f.finding.observed_at, "2026-12-20T10:00:00+01:00");

    // The same words with other evidence: one is shown, the other kept.
    let mut again = measured(s, "can 11/500.", "2026-12-21T10:00:00Z");
    again.evidence = "another way of knowing".into();
    d.desk.record_finding(VIN, &again).unwrap();
    let v = view(&d.desk, s);
    assert_eq!((v.shown.len(), v.earlier.len(), v.standing), (1, 1, Standing::Settled));
}

/// Exchanged in any order and any number of times, both hold the same.
#[test]
fn the_order_things_arrive_in_does_not_matter() {
    let run = |order: &[u8]| {
        let d = Devices::new();
        d.desk.record_finding(VIN, &measured(MODULES, "40", "2026-12-01T10:00:00Z")).unwrap();
        d.phone.record_finding(VIN, &measured(MODULES, "12", "2026-12-20T10:00:00Z")).unwrap();
        d.phone.record_finding(VIN, &measured(MODULES, "40", "2026-10-20T10:00:00Z")).unwrap();
        for step in order {
            match step {
                0 => d.send(&d.phone, &d.desk),
                _ => d.send(&d.desk, &d.phone),
            };
        }
        d.both_ways();
        assert_eq!(d.phone.ledger(VIN).unwrap(), d.desk.ledger(VIN).unwrap());
        d.phone.ledger(VIN).unwrap()
    };
    let one = run(&[0]);
    assert_eq!(one, run(&[1]));
    assert_eq!(one, run(&[1, 0, 1, 1, 0, 0]));
}

/// Once both have everything, there is nothing more to send.
#[test]
fn syncing_settles() {
    let d = Devices::new();
    d.desk.record_finding(VIN, &measured(MODULES, "40", "2026-12-01T10:00:00Z")).unwrap();
    d.phone.record_finding(VIN, &measured(GATE, "takes writes", "2026-12-20T10:00:00Z")).unwrap();
    d.both_ways();
    let before =
        (d.phone.knowledge_fingerprint().unwrap(), d.desk.knowledge_fingerprint().unwrap());
    assert!(d.send(&d.phone, &d.desk).is_empty());
    assert!(d.send(&d.desk, &d.phone).is_empty());
    let after = (d.phone.knowledge_fingerprint().unwrap(), d.desk.knowledge_fingerprint().unwrap());
    assert_eq!(before, after);
}

/// A person's choice is not overridden by a model that decides later,
/// elsewhere, without having seen it.
#[test]
fn a_person_outranks_a_later_model() {
    let d = Devices::new();
    d.desk.record_finding(VIN, &measured(MODULES, "40", "2026-12-01T10:00:00Z")).unwrap();
    d.desk.record_finding(VIN, &measured(MODULES, "12", "2026-12-20T10:00:00Z")).unwrap();
    d.both_ways();
    let (on_desk, on_phone) = (view(&d.desk, MODULES), view(&d.phone, MODULES));
    decide(&d.desk, &on_desk, Action::Keep, "12", "person");
    decide(&d.phone, &on_phone, Action::Fuller, "40", "model:test");
    d.both_ways();
    assert_eq!(claims(&view(&d.desk, MODULES)), ["12"]);
    assert_eq!(claims(&view(&d.phone, MODULES)), ["12"]);
}

#[test]
fn decisions_that_leave_everything_in_view_say_how_it_stands() {
    let store = SessionStore::open_in_memory().unwrap();
    let s = "feature.mirror_fold";
    let yes = fact(
        s,
        FindingOutcome::Established,
        "works",
        "measured_this_session",
        "2026-12-01T10:00:00Z",
    );
    let no = fact(
        s,
        FindingOutcome::RuledOut,
        "does nothing",
        "measured_this_session",
        "2026-12-02T10:00:00Z",
    );
    store.record_finding(VIN, &yes).unwrap();
    store.record_finding(VIN, &no).unwrap();
    // Opposite results are not a change of state to be tidied away by a rule.
    assert_eq!(view(&store, s).standing, Standing::Open);

    let v = view(&store, s);
    decide(&store, &v, Action::Contradiction, "works", "model:test");
    assert_eq!(view(&store, s).standing, Standing::Asking);
    assert_eq!(view(&store, s).shown.len(), 2);

    let notes = BTreeMap::from([(v.shown[0].fact.id.clone(), "the doors are locked".to_string())]);
    store
        .decide(
            VIN,
            &NewDecision {
                subject: s.into(),
                action: Action::Both,
                facts: v.shown.iter().map(|f| f.fact.id.clone()).collect(),
                notes,
                reason: "each in its own case".into(),
                decided_by: "person".into(),
            },
        )
        .unwrap();
    let v = view(&store, s);
    assert_eq!((v.shown.len(), v.standing), (2, Standing::Settled));
    assert!(store.knowledge(VIN).unwrap()[0].claim.ends_with("(when: the doors are locked)"));

    // Something new on the subject opens it again, with all of it in view.
    let third = fact(
        s,
        FindingOutcome::Observed,
        "works twice",
        "measured_this_session",
        "2026-12-03T10:00:00Z",
    );
    store.record_finding(VIN, &third).unwrap();
    let v = view(&store, s);
    assert_eq!((v.shown.len(), v.standing), (3, Standing::Open));
}

#[test]
fn a_hidden_fact_stays_hidden_on_both_and_can_be_brought_back() {
    let d = Devices::new();
    let s = "note.tires";
    let note = |at| fact(s, FindingOutcome::Observed, "bald", "user_statement", at);
    d.desk.record_finding(VIN, &note("2026-12-01T10:00:00Z")).unwrap();
    d.both_ways();
    let v = view(&d.phone, s);
    let hide = decide(&d.phone, &v, Action::Hide, "bald", "person");
    // The desk still has it and sends it again. It does not come back.
    d.send(&d.desk, &d.phone);
    assert!(d.phone.knowledge(VIN).unwrap().is_empty());
    d.both_ways();
    assert!(d.desk.knowledge(VIN).unwrap().is_empty());
    assert_eq!(view(&d.desk, s).hidden.len(), 1);

    d.desk.undo_decision(&hide, "it matters after all").unwrap();
    d.both_ways();
    assert_eq!(claims(&view(&d.phone, s)), ["bald"]);
}

fn gate(outcome: FindingOutcome, claim: &str, at: &str) -> Finding {
    fact(GATE, outcome, claim, "measured_this_session", at)
}

/// The rule that matters most here. A file in a cloud folder says a module
/// takes writes; that is shown, and it opens nothing.
#[test]
fn a_synced_measurement_never_opens_a_module_to_writes() {
    let d = Devices::new();
    let open = gate(FindingOutcome::Established, "takes writes", "2026-12-20T10:00:00Z");
    d.phone.record_finding(VIN, &open).unwrap();
    assert_eq!(d.phone.measured_and_holding(VIN).unwrap(), [GATE]);
    d.both_ways();
    assert_eq!(claims(&view(&d.desk, GATE)), ["takes writes"]);
    assert!(d.desk.measured_and_holding(VIN).unwrap().is_empty());

    // Not by a decision either.
    let v = view(&d.desk, GATE);
    decide(&d.desk, &v, Action::Keep, "takes writes", "person");
    assert!(d.desk.measured_and_holding(VIN).unwrap().is_empty());

    // Measured here, it counts.
    d.desk.record_finding(VIN, &open).unwrap();
    assert_eq!(d.desk.measured_and_holding(VIN).unwrap(), [GATE]);
}

/// Nor by a file that claims to be this device, or no device.
#[test]
fn a_synced_file_cannot_speak_for_this_device() {
    let d = Devices::new();
    d.phone
        .record_finding(
            VIN,
            &gate(FindingOutcome::Established, "takes writes", "2026-12-20T10:00:00Z"),
        )
        .unwrap();
    for forged in ["dev_desk", ""] {
        let file = d.file();
        d.phone.export_knowledge(&file).unwrap();
        rusqlite::Connection::open(&file)
            .unwrap()
            .execute("UPDATE knowledge_sightings SET device_id = ?1", [forged])
            .unwrap();
        d.desk.import_synced(&file).unwrap();
        assert!(d.desk.measured_and_holding(VIN).unwrap().is_empty(), "as {forged:?}");
    }
}

/// Another device finding it closed closes it here, whatever was seen before.
#[test]
fn a_newer_refusal_from_anywhere_closes_a_module() {
    let d = Devices::new();
    d.desk
        .record_finding(
            VIN,
            &gate(FindingOutcome::Established, "takes writes", "2026-12-01T10:00:00Z"),
        )
        .unwrap();
    d.phone
        .record_finding(VIN, &gate(FindingOutcome::RuledOut, "wants a key", "2026-12-20T10:00:00Z"))
        .unwrap();
    assert_eq!(d.desk.measured_and_holding(VIN).unwrap(), [GATE]);
    d.both_ways();
    assert!(d.desk.measured_and_holding(VIN).unwrap().is_empty());
    assert_eq!(claims(&view(&d.desk, GATE)), ["wants a key"]);
}

/// A typed sentence was once enough to open one. Hiding the fact closes it.
#[test]
fn neither_a_note_nor_a_hidden_measurement_holds() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut said = gate(FindingOutcome::Established, "takes writes", "2026-12-20T10:00:00Z");
    said.authority = "user_statement".into();
    store.record_finding(VIN, &said).unwrap();
    assert!(store.measured_and_holding(VIN).unwrap().is_empty());

    store
        .record_finding(
            VIN,
            &gate(FindingOutcome::Established, "takes them", "2026-12-20T10:00:00Z"),
        )
        .unwrap();
    assert_eq!(store.measured_and_holding(VIN).unwrap(), [GATE]);
    let v = view(&store, GATE);
    decide(&store, &v, Action::Hide, "takes them", "person");
    assert!(store.measured_and_holding(VIN).unwrap().is_empty());
}

/// An id is a digest of the words. A file that puts other words under it is
/// not telling the truth about one of the two.
#[test]
fn a_fact_whose_id_is_not_its_own_is_left_out() {
    let d = Devices::new();
    d.phone.record_finding(VIN, &measured(MODULES, "40", "2026-12-01T10:00:00Z")).unwrap();
    let file = d.file();
    d.phone.export_knowledge(&file).unwrap();
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute("UPDATE knowledge_facts SET claim = 'something else'", [])
        .unwrap();
    d.desk.import_synced(&file).unwrap();
    assert!(d.desk.knowledge(VIN).unwrap().is_empty());
}

#[test]
fn a_decision_has_to_be_about_facts_that_exist_and_say_why() {
    let store = SessionStore::open_in_memory().unwrap();
    store.record_finding(VIN, &measured(MODULES, "40", "2026-12-01T10:00:00Z")).unwrap();
    let id = view(&store, MODULES).shown[0].fact.id.clone();
    let new = |facts: Vec<String>, subject: &str, reason: &str| NewDecision {
        subject: subject.into(),
        action: Action::Hide,
        facts,
        notes: BTreeMap::new(),
        reason: reason.into(),
        decided_by: "person".into(),
    };
    assert!(store.decide(VIN, &new(vec!["made-up".into()], MODULES, "x")).is_err());
    assert!(store.decide(VIN, &new(vec![id.clone()], "bus.other", "x")).is_err());
    assert!(store.decide("SOMEOTHERVIN00001", &new(vec![id.clone()], MODULES, "x")).is_err());
    assert!(store.decide(VIN, &new(vec![id.clone()], MODULES, "  ")).is_err());
    assert!(store.decide(VIN, &new(vec![], MODULES, "x")).is_err());
    assert!(store.decide(VIN, &new(vec![id], MODULES, "x")).is_ok());
}

// ------------------------------------------------------- what a sync must keep

fn car(store: &SessionStore, vin: Option<&str>) -> VehicleId {
    let session = store.create_session(None).unwrap();
    let vehicle = store.upsert_vehicle(&Vehicle::from_vin(vin.map(String::from))).unwrap();
    store.attach_vehicle(&session.id, &vehicle.id).unwrap();
    store.append_event(&session.id, EventKind::AdapterRequest { command: "0100".into() }).unwrap();
    vehicle.id
}

fn send_sessions(d: &Devices, from: &SessionStore, to: &SessionStore) {
    for s in from.shareable_sessions().unwrap() {
        let file = d.file();
        from.export_session(&s.id, &file).unwrap();
        to.import_synced(&file).unwrap();
    }
}

#[test]
fn a_name_follows_the_newest_naming_and_clearing_one_counts() {
    let d = Devices::new();
    let on_phone = car(&d.phone, Some(VIN));
    let on_desk = car(&d.desk, Some(VIN));
    let name = |s: &SessionStore| s.garage().unwrap()[0].nickname.clone();
    d.phone.set_nickname(&on_phone, Some("Truck")).unwrap();
    d.both_ways();
    assert_eq!(name(&d.desk).as_deref(), Some("Truck"));
    d.desk.set_nickname(&on_desk, Some("Work truck")).unwrap();
    d.both_ways();
    assert_eq!(name(&d.phone).as_deref(), Some("Work truck"));
    d.phone.set_nickname(&on_phone, None).unwrap();
    d.both_ways();
    assert_eq!(name(&d.desk), None);
}

#[test]
fn a_car_folded_into_another_does_not_come_back() {
    let d = Devices::new();
    let truck = car(&d.phone, Some(VIN));
    let nameless = car(&d.phone, None);
    // The desk has both, before anybody says they are the same car.
    d.both_ways();
    send_sessions(&d, &d.phone, &d.desk);
    assert_eq!(d.desk.garage().unwrap().len(), 2);

    d.phone.merge_vehicle(&nameless, &truck).unwrap();
    d.both_ways();
    send_sessions(&d, &d.desk, &d.phone);
    for (who, store) in [("phone", &d.phone), ("desk", &d.desk)] {
        let garage = store.garage().unwrap();
        assert_eq!(garage.len(), 1, "{who}");
        assert_eq!(garage[0].session_count, 2, "{who}");
    }
}

#[test]
fn a_removed_file_stays_removed_until_a_newer_one_is_imported() {
    let d = Devices::new();
    d.desk.store_as_built(VIN, None, "{\"first\":true}").unwrap();
    d.both_ways();
    assert!(d.phone.as_built(VIN).unwrap().is_some());
    d.phone.forget_as_built(VIN).unwrap();
    d.both_ways();
    assert!(d.phone.as_built(VIN).unwrap().is_none());
    assert!(d.desk.as_built(VIN).unwrap().is_none());
    d.desk.store_as_built(VIN, None, "{\"second\":true}").unwrap();
    d.both_ways();
    assert!(d.phone.as_built(VIN).unwrap().is_some());
}

#[test]
fn one_session_goes_across_alone_and_whole() {
    let d = Devices::new();
    car(&d.phone, Some(VIN));
    car(&d.phone, Some("JM1BPBKL5P1600000"));
    let all = d.phone.shareable_sessions().unwrap();
    assert_eq!(all.len(), 2);
    let file = d.file();
    d.phone.export_session(&all[0].id, &file).unwrap();
    let summary = d.desk.import_synced(&file).unwrap();
    assert_eq!((summary.sessions_added, summary.vehicles_added), (1, 1));
    assert_eq!(d.desk.shareable_sessions().unwrap(), all[..1]);
    assert!(d.phone.export_session("ses_nothing", d.file()).is_err());
}

#[test]
fn files_already_dealt_with_are_remembered_by_this_device_only() {
    let d = Devices::new();
    let bad =
        HandledFile { name: "a".into(), revision: "1".into(), problem: Some("damaged".into()) };
    d.phone.note_handled(&bad).unwrap();
    assert_eq!(d.phone.handled_files().unwrap(), [bad]);
    d.both_ways();
    assert!(d.desk.handled_files().unwrap().is_empty());
    d.phone.forget_handled_files().unwrap();
    assert!(d.phone.handled_files().unwrap().is_empty());
}

/// What was recorded before this existed is all still there, as this device's.
#[test]
fn an_older_database_keeps_everything_it_knew() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL,
                                             applied_at TEXT NOT NULL);",
        )
        .unwrap();
        for m in aim_session::MIGRATIONS.iter().filter(|m| m.version < 9) {
            conn.execute_batch(m.sql).unwrap();
            conn.execute("INSERT INTO schema_migrations VALUES (?1, ?2, '')", (m.version, m.name))
                .unwrap();
        }
        conn.execute(
            "INSERT INTO vehicle_knowledge VALUES
             (?1, ?2, 'established', 'takes writes', 'probed', 'measured_this_session',
              '2026-09-13T10:00:00Z', 'ses_1')",
            [VIN, GATE],
        )
        .unwrap();
    }
    let store = SessionStore::open(&path).unwrap();
    assert_eq!(store.knowledge(VIN).unwrap()[0].session_id.as_deref(), Some("ses_1"));
    assert_eq!(store.measured_and_holding(VIN).unwrap(), [GATE]);
    store.set_device("dev_me", "Me").unwrap();
    assert_eq!(store.measured_and_holding(VIN).unwrap(), [GATE], "still its own");
    assert_eq!(view(&store, GATE).shown[0].fact.sightings[0].device_id, "dev_me");
    assert!(Timestamp::parse_rfc3339(&view(&store, GATE).shown[0].fact.first_seen_at).is_some());
}
