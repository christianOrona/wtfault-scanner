//! Later visits ask the computers a car is known to have, and do not search
//! for them again.
//!
//! Counted in what is sent to the adapter, because that is what the person at
//! the car waits for: a 2019 F-250 (2026-12-23) spent 164 s on a full scan,
//! about 100 of it on addresses where nothing lives.

use aim_adapter::{DiagnosticAdapter, Elm327Adapter, Elm327Config};
use aim_decoders::DecoderSet;
use aim_diagnostics::DiagnosticService;
use aim_safety::SafetyGate;
use aim_session::SessionStore;
use aim_simulator::{AdapterPersonality, ScenarioId, SimulatedTransport, VirtualVehicle};
use aim_types::{EventKind, ToolResult};
use std::sync::Arc;

const USER: &str = "user:test";

fn mx() -> AdapterPersonality {
    AdapterPersonality::obdlink_mx()
}

/// Another visit to the truck, with whatever happened to it in between.
fn visit(
    store: &SessionStore,
    adapter: AdapterPersonality,
    since: impl FnOnce(&mut VirtualVehicle),
) -> DiagnosticService {
    let mut truck = VirtualVehicle::f250_2019(ScenarioId::Healthy);
    since(&mut truck);
    let transport = SimulatedTransport::with_vehicle(truck, adapter);
    let adapter: Box<dyn DiagnosticAdapter> =
        Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::fast()));
    let decoders = Arc::new(DecoderSet::generic_obd().unwrap());
    let mut service =
        DiagnosticService::start(adapter, store.clone(), decoders, SafetyGate::phase1(), None)
            .unwrap();
    assert!(service.connect(USER).success, "connect");
    assert!(service.identify_vehicle(USER).success, "identify");
    assert!(service.scan_primary_modules(USER).success, "primary scan");
    service
}

fn sent(service: &DiagnosticService) -> Vec<String> {
    let events = service.store().events_since(service.session_id(), 0, 100_000).unwrap();
    events
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::AdapterRequest { command } => Some(command),
            _ => None,
        })
        .collect()
}

/// What `work` sent, and what it came to.
fn asking(
    service: &mut DiagnosticService,
    work: impl FnOnce(&mut DiagnosticService) -> ToolResult,
) -> (Vec<String>, ToolResult) {
    let before = sent(service).len();
    let result = work(service);
    assert!(result.success, "{:?}", result.error);
    (sent(service).split_off(before), result)
}

fn keys(result: &ToolResult) -> Vec<String> {
    let data = result.data.as_ref().unwrap();
    let mut keys: Vec<String> = data["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["module_key"].as_str().unwrap().to_string())
        .collect();
    keys.sort();
    keys
}

fn data<'a>(result: &'a ToolResult, field: &str) -> &'a serde_json::Value {
    &result.data.as_ref().unwrap()[field]
}

#[test]
fn a_second_visit_reads_the_same_computers_without_searching() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut first = visit(&store, mx(), |_| {});
    let (searched, full) = asking(&mut first, |s| s.scan_all_modules(USER));
    assert_eq!(data(&full, "searched"), true);

    let mut second = visit(&store, mx(), |_| {});
    let (asked, known) = asking(&mut second, |s| s.scan_known_modules(4, false, USER));
    assert_eq!(data(&known, "searched"), false);
    assert_eq!(keys(&known), keys(&full), "the same computers");
    assert_eq!(data(&known, "fault_count"), data(&full, "fault_count"), "and the same faults");
    assert_eq!(data(&known, "quiet"), &serde_json::json!([]));
    assert!(asked.len() * 5 < searched.len(), "{} against {}", asked.len(), searched.len());

    // What each one is was not asked again, and is still known.
    let named = |s: &DiagnosticService| {
        let all = s.store().modules(s.session_id()).unwrap();
        let mut all: Vec<_> = all
            .into_iter()
            .filter(|m| m.identity.uds_identification_read)
            // One that says nothing about itself goes by its address, which is
            // worded differently by the scan that found it first.
            .filter(|m| !m.name.contains(" at "))
            .map(|m| (m.module_key, m.name, m.identity.identifiers))
            .collect();
        all.sort();
        all
    };
    assert_eq!(named(&second), named(&first));
    assert!(named(&second).iter().any(|(_, name, _)| name == "Driver door module (DDM)"));

    // Not even of the ones this visit had already met before the scan, whose
    // newest record is still blank.
    let asked_of_body = asked
        .iter()
        .skip_while(|c| *c != "ATSH7A0")
        .take_while(|c| *c == "ATSH7A0" || !c.starts_with("ATSH"))
        .filter(|c| c.starts_with("22F1"))
        .count();
    let identifying = asked.iter().filter(|c| c.starts_with("22F1")).count();
    assert!(asked_of_body <= 1 && identifying <= 2 * keys(&known).len(), "{asked:?}");

    // The adapter is back on the bus everything else expects.
    assert!(second.read_dtcs(Some("ECU_7E8"), USER).success);
}

/// The door module's software was updated by a dealer: it is read in full.
#[test]
fn new_software_is_noticed() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut first = visit(&store, mx(), |_| {});
    assert!(first.scan_all_modules(USER).success);

    let mut second = visit(&store, mx(), |truck| {
        let door = truck.secondary_ecus.iter_mut().find(|e| e.response_id == 0x72E).unwrap();
        door.config_records.insert(0xF188, b"NEW-SOFTWARE".to_vec());
    });
    let (_, known) = asking(&mut second, |s| s.scan_known_modules(4, false, USER));
    assert!(keys(&known).contains(&"BUS2_72E".to_string()));
    let door = second
        .store()
        .modules(second.session_id())
        .unwrap()
        .into_iter()
        .find(|m| m.module_key == "BUS2_72E")
        .unwrap();
    let software = door.identity.identifiers.get("F188").map(String::as_str);
    assert_eq!(software, Some("NEW-SOFTWARE"), "{:?}", door.identity);
}

/// One gone quiet is named, and does not set off a search.
#[test]
fn a_computer_that_does_not_answer_is_named() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut first = visit(&store, mx(), |_| {});
    assert!(first.scan_all_modules(USER).success);
    let known = first.store().modules_for_vehicle(&first.vehicle().unwrap().id).unwrap();
    assert!(known.len() >= 4, "enough that one is not a quarter: {}", known.len());

    let mut second = visit(&store, mx(), |truck| truck.ecus.retain(|e| e.response_id != 0x7A8));
    let (_, scan) = asking(&mut second, |s| s.scan_known_modules(4, false, USER));
    let quiet = data(&scan, "quiet").as_array().unwrap();
    assert_eq!(data(&scan, "searched"), false);
    assert_eq!(quiet.len(), 1, "{quiet:?}");
    assert_eq!(quiet[0]["module_key"], "ECU_7A8");
    assert_eq!(quiet[0]["name"], "BODY CONTROL MODULE");
    assert!(scan.warnings.iter().any(|w| w.code == "known_modules_quiet"));
    assert!(!keys(&scan).contains(&"ECU_7A8".to_string()));
}

/// Most of them quiet is a car that is not awake, or not the car it was. Then
/// it is searched, and a computer nobody knew about is found.
#[test]
fn many_quiet_computers_bring_the_search_back() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut first = visit(&store, mx(), |_| {});
    assert!(first.scan_all_modules(USER).success);

    let mut second = visit(&store, mx(), |truck| {
        for ecu in &mut truck.secondary_ecus {
            ecu.response_id += 0x10;
        }
    });
    let (_, scan) = asking(&mut second, |s| s.scan_known_modules(4, false, USER));
    assert!(keys(&scan).contains(&"BUS2_73E".to_string()), "{:?}", keys(&scan));
}

/// The first visit was with an adapter that has one bus. Knowing nothing about
/// the second is not knowing there is nothing on it.
#[test]
fn a_second_bus_never_reached_is_searched_and_one_found_empty_is_not() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut first = visit(&store, AdapterPersonality::cheap_clone_v2_1(), |_| {});
    let (_, one_bus) = asking(&mut first, |s| s.scan_all_modules(USER));
    assert!(!keys(&one_bus).iter().any(|k| k.starts_with("BUS2_")));

    let mut second = visit(&store, mx(), |_| {});
    let (_, scan) = asking(&mut second, |s| s.scan_known_modules(4, false, USER));
    assert!(keys(&scan).iter().any(|k| k.starts_with("BUS2_")), "{:?}", keys(&scan));

    let store = SessionStore::open_in_memory().unwrap();
    let empty = |truck: &mut VirtualVehicle| truck.secondary_ecus.clear();
    let mut first = visit(&store, mx(), empty);
    assert!(first.scan_all_modules(USER).success);
    let mut second = visit(&store, mx(), empty);
    let (asked, _) = asking(&mut second, |s| s.scan_known_modules(4, true, USER));
    assert!(!asked.iter().any(|c| c.starts_with("STP5")), "the second bus was left alone");
}

/// The last checkup is known and the visit it came from is not, so the modules
/// on record are only the few that every visit finds. Trusting them would leave
/// most of the car unread for months.
#[test]
fn fewer_on_record_than_answered_last_time_is_searched() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut first = visit(&store, mx(), |_| {});
    let (_, scan) = asking(&mut first, |s| s.scan_known_modules(4, false, USER));
    assert!(keys(&scan).iter().any(|k| k.starts_with("BUS2_")));
    assert!(keys(&scan).contains(&"ECU_7A8".to_string()), "{:?}", keys(&scan));
}

/// Readiness is emissions data. After a full scan the list of modules holds
/// every body module as well, and each used to be asked four times.
#[test]
fn readiness_is_asked_only_of_modules_that_can_have_it() {
    let store = SessionStore::open_in_memory().unwrap();
    let mut truck = visit(&store, mx(), |_| {});
    let (before, short) = asking(&mut truck, |s| s.read_readiness(USER));
    assert!(truck.scan_all_modules(USER).success);
    let (after, full) = asking(&mut truck, |s| s.read_readiness(USER));
    assert_eq!(data(&full, "module_count"), data(&short, "module_count"));
    let questions = |sent: &[String]| sent.iter().filter(|c| c.starts_with("01")).count();
    assert_eq!(questions(&after), questions(&before), "{after:?}");
}
