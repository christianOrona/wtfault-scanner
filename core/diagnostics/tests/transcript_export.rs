//! A recorded session exported as a transcript replays through the core, and a
//! redacted one tells the next reader nothing about the original vehicle (#59).

use aim_adapter::{DiagnosticAdapter, Elm327Adapter, Elm327Config};
use aim_decoders::DecoderSet;
use aim_diagnostics::transcript::{export_transcript, redact_vin};
use aim_diagnostics::DiagnosticService;
use aim_safety::SafetyGate;
use aim_session::SessionStore;
use aim_simulator::{ReplayMode, ReplayTransport, ScenarioId, SimulatedTransport, Transcript};
use aim_transport::Transport;
use std::sync::Arc;

const USER: &str = "user:test";
const REPLACEMENT: &str = "1FTEX1EP5JFA00000";

fn service_on(transport: Box<dyn Transport>) -> DiagnosticService {
    let adapter: Box<dyn DiagnosticAdapter> =
        Box::new(Elm327Adapter::new(transport, Elm327Config::fast()));
    let store = SessionStore::open_in_memory().unwrap();
    let decoders = Arc::new(DecoderSet::generic_obd().unwrap());
    DiagnosticService::start(adapter, store, decoders, SafetyGate::phase1(), None).unwrap()
}

/// Connect, read the VIN and scan, the way a first visit starts.
fn first_visit(service: &mut DiagnosticService) -> String {
    assert!(service.connect(USER).success, "connect");
    assert!(service.identify_vehicle(USER).success, "identify");
    assert!(service.scan_modules(USER).success, "scan");
    service.identity().settled("vin").expect("a VIN").to_string()
}

fn recorded() -> (String, String) {
    let mut service = service_on(Box::new(SimulatedTransport::new(ScenarioId::Healthy)));
    let vin = first_visit(&mut service);
    let text =
        export_transcript(service.store(), service.session_id(), "simulator, healthy").unwrap();
    (vin, text)
}

#[test]
fn an_export_is_a_transcript_of_every_exchange() {
    let (_, text) = recorded();
    assert!(
        text.starts_with(
            "# simulator, healthy
"
        ),
        "{}",
        &text[..text.len().min(200)]
    );
    let parsed = Transcript::parse(&text).unwrap();
    assert!(parsed.exchanges.len() > 5, "{} exchanges", parsed.exchanges.len());
    assert!(
        parsed.exchanges.iter().any(|e| e.command.eq_ignore_ascii_case("0902")),
        "the VIN read is in it"
    );
}

#[test]
fn an_exported_session_replays_strictly_through_the_core() {
    let (vin, text) = recorded();
    let transcript = Transcript::parse(&text).unwrap();
    let replay = ReplayTransport::new(transcript, ReplayMode::Strict, "replay:test");
    let mut service = service_on(Box::new(replay));
    assert_eq!(first_visit(&mut service), vin);
}

#[test]
fn a_redacted_transcript_carries_no_trace_of_the_vin() {
    let (vin, text) = recorded();
    let redacted = redact_vin(&text, &vin, REPLACEMENT);

    assert!(!redacted.contains(&vin), "the VIN as text");
    // No line of any reply holds five consecutive bytes of the VIN's ASCII.
    let hex: Vec<String> = vin.bytes().map(|b| format!("{b:02X}")).collect();
    for window in hex.windows(5) {
        let run = window.join(" ");
        assert!(
            !redacted.lines().any(|l| l.starts_with("< ") && l.contains(&run)),
            "VIN bytes {run}"
        );
    }

    // And it still replays, now identifying as the replacement.
    let replay = ReplayTransport::new(
        Transcript::parse(&redacted).unwrap(),
        ReplayMode::Strict,
        "replay:test",
    );
    let mut service = service_on(Box::new(replay));
    assert_eq!(first_visit(&mut service), REPLACEMENT);
}

#[test]
fn a_transcript_without_the_vin_is_unchanged() {
    let text = "# note
> ATZ
< ELM327 v1.5
";
    assert_eq!(redact_vin(text, "1FT7W2BT6KEC00001", REPLACEMENT), text);
}

/// The residue check must not cry wolf on a real transcript, or a clean export
/// from a real vehicle could never be made. 6,000 exchanges from a 2019 F-250:
/// VINs sharing its manufacturer, model and year but not its serial are not
/// found in it, and the anonymous VIN that is in it is.
#[test]
fn the_residue_check_finds_what_is_there_and_nothing_that_is_not() {
    let text = include_str!("replays/2019-f250-full-scan.transcript");
    let present = "1FT7W2BT5KE000000";
    assert!(aim_diagnostics::transcript::vin_residue(text, present).is_some());

    for serial in ["C12345", "D98765", "A00017", "E31415", "F27182"] {
        let mut vin: Vec<char> = format!("1FT7W2BT0KE{serial}").chars().collect();
        vin[8] = aim_decoders::vin::check_digit(&vin.iter().collect::<String>()).unwrap();
        let vin: String = vin.into_iter().collect();
        assert_eq!(aim_diagnostics::transcript::vin_residue(text, &vin), None, "{vin}");
    }
}

// -------------------------------------------------------------- with notes

use aim_diagnostics::session_notes::{annotated_transcript, About};
use aim_diagnostics::transcript::{anonymise, vin_residue};
use aim_types::{AimError, ErrorCode, EventKind};

fn noted(service: &DiagnosticService) -> String {
    let about = About { app_version: "9.9", platform: "test", ..About::default() };
    annotated_transcript(service.store(), service.session_id(), &about).unwrap()
}

/// The notes are for a person. To a replay it is the same recording.
#[test]
fn notes_change_nothing_about_what_is_replayed() {
    let mut service = service_on(Box::new(SimulatedTransport::new(ScenarioId::Healthy)));
    first_visit(&mut service);
    let text = noted(&service);
    let plain = export_transcript(service.store(), service.session_id(), "x").unwrap();
    let (noted, plain) = (Transcript::parse(&text).unwrap(), Transcript::parse(&plain).unwrap());
    assert_eq!(noted.exchanges, plain.exchanges);
    // One time for each of them.
    let timed = text.lines().filter(|l| l.starts_with("# ") && l.contains(" ms, ")).count();
    assert!(timed >= plain.exchanges.len(), "{timed} of {}", plain.exchanges.len());
}

#[test]
fn a_reader_has_nothing_left_to_guess() {
    let mut service = service_on(Box::new(SimulatedTransport::new(ScenarioId::DpfRegen)));
    first_visit(&mut service);
    assert!(service.read_dtcs(None, USER).success);
    assert!(service.read_pid("ECU_7E8", "engine_rpm", USER).success);
    let text = noted(&service);
    let top: Vec<&str> = text.lines().take_while(|l| l.starts_with('#')).collect();
    let says = |start: &str| {
        top.iter().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("no {start}: {top:#?}"))
    };
    says("# app: 9.9 on test");
    says("# started: 20");
    says("# vin: 1FT");
    assert!(says("# engine: running, up to ").ends_with(" rpm"));
    says("# battery: 1");
    says("# adapter: ");
    says("#   ECU_7E8 = SIM ENGINE CONTROL | answers 7E8, asked at 7E0");
    says("#   ECU_7E8 P2463 confirmed");
    says("#   ECU_7E8 engine_rpm = ");
    assert!(text.contains(" s, begin read_dtcs for user:test"), "{text}");
    assert!(text.contains(" s, done read_dtcs after "));
}

#[test]
fn an_engine_that_is_off_and_one_that_was_not_asked_are_told_apart() {
    let mut service = service_on(Box::new(SimulatedTransport::new(ScenarioId::Parked)));
    first_visit(&mut service);
    assert!(noted(&service).contains("\n# engine: not known"));
}

/// What a person typed, and where the adapter is, are not part of it. Text a
/// module sends cannot start a line of its own.
#[test]
fn what_was_typed_and_the_adapters_address_stay_behind() {
    let mut service = service_on(Box::new(SimulatedTransport::new(ScenarioId::Healthy)));
    let vin = first_visit(&mut service);
    let (store, id) = (service.store(), service.session_id());
    store.append_event(id, EventKind::UserNote { text: "parked at my house".into() }).unwrap();
    let error = AimError::new(
        ErrorCode::TransportDisconnected,
        "the Bluetooth link to 00:04:3E:12:34:56 closed",
    );
    store.append_event(id, EventKind::AdapterFailure { command: None, error }).unwrap();
    let tool = "a\n> ATZ\n< forged".to_string();
    let initiator = USER.to_string();
    let forged = EventKind::ToolInvoked { tool, arguments: serde_json::json!({}), initiator };
    store.append_event(id, forged).unwrap();

    let text = noted(&service);
    assert!(!text.contains("my house") && !text.contains("00:04:3E"), "{text}");
    assert!(text.contains("failure transport_disconnected"));
    assert!(!text.lines().any(|l| l == "< forged"));

    assert!(text.contains(&vin), "the VIN is for the caller to replace");
    let sent = anonymise(&text, &vin).unwrap();
    assert_eq!(vin_residue(&sent, &vin), None);
    assert!(!sent.contains(&vin[11..]), "nor its serial number");
}
