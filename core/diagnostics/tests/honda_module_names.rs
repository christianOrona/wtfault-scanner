//! A second manufacturer's modules named from data (#15).
//!
//! Every module on the owner's 2023 Odyssey refused every standard name
//! identifier, so 11 of 13 were listed by address. Hondas report a part number
//! at F181, and `vehicle-profiles/honda/modules.yaml` names a module by its
//! base, the same way Ford's table does, with no Honda code in the core.
//!
//! That visit never asked F181, so the real recording cannot show it. These
//! tests replay that recording with F181 replies added for six of its
//! modules (one of which never reaches the question), using public part numbers for the Odyssey from openpilot. The
//! added replies are not measured: they show the core would name the modules
//! if the car answered as openpilot's data says it does, and nothing more.
//! The recorded session's own baseline stays where it is.

use aim_adapter::{DiagnosticAdapter, Elm327Adapter, Elm327Config};
use aim_decoders::DecoderSet;
use aim_diagnostics::DiagnosticService;
use aim_safety::SafetyGate;
use aim_session::SessionStore;
use aim_simulator::{ReplayMode, ReplayTransport, Transcript};
use std::collections::BTreeMap;
use std::sync::Arc;

const USER: &str = "user:test";
const ODYSSEY: &str = include_str!("replays/2023-honda-odyssey-first-scan.transcript");

/// An ISO-TP reply to `22 F181` from the module at `18DAF1xx`, as an
/// OBDLink with headers on prints it.
fn f181_reply(module: u8, part: &str) -> String {
    let mut payload = vec![0x62, 0xF1, 0x81];
    payload.extend_from_slice(part.as_bytes());
    payload.extend_from_slice(&[0, 0]);
    let header = format!("18 DA F1 {module:02X}");
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");

    let mut lines = vec![format!("< {header} 10 {:02X} {}", payload.len(), hex(&payload[..6]))];
    for (i, chunk) in payload[6..].chunks(7).enumerate() {
        let mut frame = chunk.to_vec();
        frame.resize(7, 0x55);
        lines.push(format!("< {header} {:02X} {}", 0x21 + (i % 16), hex(&frame)));
    }
    format!("> ATCP18\n< OK\n> ATSHDA{module:02X}F1\n< OK\n> 22F181\n{}\n", lines.join("\n"))
}

/// The Odyssey's recorded session, with F181 answered by these modules.
fn odyssey_with_part_numbers(parts: &[(u8, &str)]) -> String {
    let mut text = ODYSSEY.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    for (module, part) in parts {
        text.push_str(&f181_reply(*module, part));
    }
    text
}

/// Connect, identify and scan as a first visit does, and return the module
/// names by address.
fn names_after_a_first_visit(text: &str) -> (DiagnosticService, BTreeMap<String, String>) {
    let transcript = Transcript::parse(text).unwrap();
    let transport = ReplayTransport::new(transcript, ReplayMode::Lookup, "replay");
    let adapter: Box<dyn DiagnosticAdapter> =
        Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::fast()));
    let mut service = DiagnosticService::start(
        adapter,
        SessionStore::open_in_memory().unwrap(),
        Arc::new(DecoderSet::generic_obd().unwrap()),
        SafetyGate::phase1(),
        None,
    )
    .unwrap();
    let _ = service.connect(USER);
    let _ = service.identify_vehicle(USER);
    let _ = service.scan_modules(USER);
    let _ = service.scan_all_modules(USER);

    let names = service
        .store()
        .modules(service.session_id())
        .unwrap()
        .into_iter()
        .map(|m| (m.address, m.name))
        .collect();
    (service, names)
}

/// Public part numbers for the 2018-on Odyssey (openpilot's Honda firmware
/// fingerprints), at addresses that answered on the owner's 2023 Odyssey.
const PUBLIC_ODYSSEY_PARTS: &[(u8, &str)] = &[
    (0x0B, "54008-THR-A020"),
    // On that visit 18DAF128 gave no answer at all to its first
    // identification request, so its read stops before F181 and it keeps its
    // address whatever this says.
    (0x28, "57114-THR-A110"),
    (0x30, "39990-THR-A030"),
    (0x53, "77959-THR-A110"),
    (0xEF, "38897-THR-A020"),
    // Public data has 36161 at both the radar and the camera, so the table
    // leaves it out and this module keeps its address.
    (0xB0, "36161-THR-A030"),
];

#[test]
fn hondas_report_their_part_number_at_f181_and_are_named_by_its_base() {
    let (service, names) =
        names_after_a_first_visit(&odyssey_with_part_numbers(PUBLIC_ODYSSEY_PARTS));
    assert_eq!(service.identity().settled("make"), Some("Honda (US)"));

    assert_eq!(names["18DAF10B"], "Shift-by-wire control module");
    assert_eq!(names["18DAF128"], "Module at 18DAF128");
    assert_eq!(names["18DAF130"], "Electric power steering module (EPS)");
    assert_eq!(names["18DAF153"], "Restraints control module (SRS)");
    assert_eq!(names["18DAF1EF"], "Gateway module");
    assert_eq!(names["18DAF1B0"], "Module at 18DAF1B0", "an ambiguous base is not guessed at");
    // Nothing answered F181 here, so these keep their addresses.
    assert_eq!(names["18DAF126"], "Module at 18DAF126");
    assert_eq!(names["18DAF12B"], "Module at 18DAF12B");
    assert_eq!(names.len(), 13, "{names:#?}");

    let findings = service.store().knowledge(service.identity().settled("vin").unwrap());
    let finding = findings
        .unwrap()
        .into_iter()
        .find(|f| f.subject == "module.ECU_18DAF130.identity")
        .expect("the naming is recorded as a finding");
    assert_eq!(
        finding.claim,
        "ECU_18DAF130 reports Honda part number 39990-THR-A030, which names it: Electric power steering module (EPS)."
    );
    assert!(finding.evidence.contains("F181"), "{}", finding.evidence);
    assert!(
        finding.evidence.contains("vehicle-profiles/honda/modules.yaml"),
        "{}",
        finding.evidence
    );
}

#[test]
fn the_recorded_odyssey_without_f181_keeps_eleven_modules_at_their_addresses() {
    let (_, names) = names_after_a_first_visit(ODYSSEY);
    let by_address = names.values().filter(|n| n.starts_with("Module at ")).count();
    assert_eq!(names.len(), 13);
    assert_eq!(by_address, 11, "{names:#?}");
}
