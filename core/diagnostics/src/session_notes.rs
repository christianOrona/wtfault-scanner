//! A session as one text file that says everything about the visit.
//!
//! [`crate::transcript`] writes what went over the wire, which is enough to
//! replay a visit and not enough to understand one. A checkup of a 2019 F-250
//! (2026-12-23) arrived that way: what it had been slow at, and that the engine
//! was off throughout, had to be worked out from elsewhere or guessed.
//!
//! This is the same transcript with notes: at the top what the car and the
//! adapter are and what was found, and after each exchange when it was sent and
//! how long the answer took. Every note is a `#` line, which a replay and the
//! report endpoint have always passed over, so the file still does everything
//! it did, in this version and the ones before it.
//!
//! # What is left out
//!
//! What a person typed: chat, notes and the session's label. The Bluetooth
//! address of the adapter. The VIN is in it, for the caller to replace with
//! [`crate::transcript::anonymise`] before the text leaves the machine.

use crate::VehicleName;
use aim_session::SessionStore;
use aim_types::{AimResult, DtcStatus, EventKind, Module, SessionEvent, SessionId, Timestamp};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What is known about a session outside its own recording.
#[derive(Debug, Default)]
pub struct About<'a> {
    /// The app's version.
    pub app_version: &'a str,
    /// The operating system and architecture.
    pub platform: &'a str,
    /// The car's name, with what a look-up added.
    pub vehicle: Option<&'a VehicleName>,
    /// The checkup finished during this session, as it is kept.
    pub checkup: Option<&'a Value>,
}

/// One value on one line, whatever was in it.
fn line(s: &str) -> String {
    let clean: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Seconds from the start of the session, to the millisecond.
fn since(start: Timestamp, at: Timestamp) -> f64 {
    (at.unix_millis() - start.unix_millis()) as f64 / 1000.0
}

/// A number as short as it can be said without changing it much.
fn number(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Everything recorded in a session, with notes, as transcript text.
///
/// The first line is `# session <id>`.
pub fn annotated_transcript(
    store: &SessionStore,
    id: &SessionId,
    about: &About<'_>,
) -> AimResult<String> {
    let mut events = Vec::new();
    let mut after = 0;
    loop {
        let more = store.events_since(id, after, 1000)?;
        let Some(last) = more.last() else { break };
        after = last.seq;
        events.extend(more);
    }
    let mut out = summary(store, id, about, &events)?;
    let start = store.get_session(id)?.started_at;
    timeline(&mut out, start, &events);
    Ok(out)
}

fn summary(
    store: &SessionStore,
    id: &SessionId,
    about: &About<'_>,
    events: &[SessionEvent],
) -> AimResult<String> {
    let mut out = String::new();
    let mut note = |s: String| {
        let _ = writeln!(out, "# {s}");
    };
    let session = store.get_session(id)?;
    let start = session.started_at;
    note(format!("session {id}"));
    note("Lines starting with # are notes. Times are seconds from the start.".into());
    note(format!("app: {} on {}", line(about.app_version), line(about.platform)));
    let lasted = events.last().map_or(0.0, |e| since(start, e.timestamp));
    note(format!(
        "started: {start}, recorded for {lasted:.1} s{}",
        if session.ended_at.is_some() { "" } else { ", still open" }
    ));

    // ---- the car
    let vehicle = match &session.vehicle_id {
        Some(v) => store.get_vehicle(v)?,
        None => None,
    };
    let name = about.vehicle.map(|n| match &n.detail {
        Some(detail) => format!("{}, {detail}", n.text),
        None => n.text.clone(),
    });
    note(format!("vehicle: {}", line(name.as_deref().unwrap_or("not identified"))));
    if let Some(vin) = vehicle.as_ref().and_then(|v| v.vin.as_deref()) {
        note(format!("vin: {}", line(vin)));
    }
    let measurements = store.measurements(id, None, u32::MAX)?;
    let speeds: Vec<f64> = measurements
        .iter()
        .filter(|m| m.signal_id == "engine_rpm")
        .filter_map(|m| m.value)
        .collect();
    let fastest = speeds.iter().copied().fold(f64::MIN, f64::max);
    note(match (speeds.is_empty(), fastest > 0.0) {
        (true, _) => "engine: not known, its speed was not read or not answered".into(),
        (_, true) => format!("engine: running, up to {} rpm", number(fastest)),
        (_, false) => "engine: not running, 0 rpm".into(),
    });
    let volts: Vec<&str> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::AdapterResponse { command, lines, .. } if command == "ATRV" => {
                lines.first().map(String::as_str)
            }
            _ => None,
        })
        .collect();
    if let (Some(first), Some(last)) = (volts.first(), volts.last()) {
        let later = if first == last { String::new() } else { format!(", {} later", line(last)) };
        note(format!("battery: {} at the connector{later}", line(first)));
    }

    // ---- the adapter
    let adapter = events.iter().rev().find_map(|e| match &e.kind {
        EventKind::AdapterIdentified { capabilities } => Some(capabilities),
        _ => None,
    });
    if let Some(a) = adapter {
        note(format!(
            "adapter: {} {}, {}, over {}, {}",
            line(&a.vendor),
            line(&a.model),
            line(a.firmware.as_deref().unwrap_or("firmware not said")),
            serde_json::to_value(a.transport)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default(),
            if a.multiple_can_buses { "reaches a second bus" } else { "one bus" },
        ));
    }

    // ---- what is in it, and what it said
    let modules = store.modules(id)?;
    let by_id: BTreeMap<&str, &Module> = modules.iter().map(|m| (m.id.as_str(), m)).collect();
    note(format!("computers: {}", modules.len()));
    for m in &modules {
        let mut said = vec![format!("answers {}", m.address)];
        if let Some(asked) = &m.request_address {
            said.push(format!("asked at {asked}"));
        }
        said.push(m.protocol.label().to_string());
        let i = &m.identity;
        if !i.calibration_ids.is_empty() {
            said.push(format!("calibration {}", i.calibration_ids.join(" ")));
        }
        said.extend(i.identifiers.iter().map(|(did, text)| format!("{did} {text}")));
        note(format!("  {} = {} | {}", m.module_key, line(&m.name), line(&said.join(", "))));
    }
    let codes = store.dtcs(id, None)?;
    note(format!("fault codes: {}", codes.len()));
    for c in &codes {
        let module = by_id.get(c.module_id.as_str()).map_or("?", |m| m.module_key.as_str());
        let meaning = c.description.as_deref().map(|d| format!(" | {}", line(d)));
        let status = status(c.status);
        note(format!("  {module} {} {status}{}", line(&c.code), meaning.unwrap_or_default()));
    }

    // The last value of each reading, and the range where there were several.
    let mut readings: BTreeMap<(&str, &str), Vec<&aim_types::Measurement>> = BTreeMap::new();
    for m in measurements.iter().filter(|m| m.signal_id != "vin") {
        let module = by_id.get(m.module_id.as_str()).map_or("?", |m| m.module_key.as_str());
        readings.entry((module, &m.signal_id)).or_default().push(m);
    }
    note(format!("readings: {}", readings.len()));
    for ((module, signal), mut all) in readings {
        all.sort_by_key(|m| m.timestamp);
        let Some(last) = all.last() else { continue };
        let unit = last.unit.as_deref().map(|u| format!(" {}", line(u))).unwrap_or_default();
        let value = match (last.value, &last.text_value) {
            (Some(v), _) => number(v),
            (None, Some(text)) => line(text),
            (None, None) => format!("raw {}", line(&last.raw_value)),
        };
        let values: Vec<f64> = all.iter().filter_map(|m| m.value).collect();
        let range = (values.len() > 1).then(|| {
            let low = values.iter().copied().fold(f64::MAX, f64::min);
            let high = values.iter().copied().fold(f64::MIN, f64::max);
            format!(" | {} times, {} to {}", values.len(), number(low), number(high))
        });
        note(format!("  {module} {signal} = {value}{unit}{}", range.unwrap_or_default()));
    }

    if let Some(kept) = about.checkup {
        let text = |v: &Value| line(v.as_str().unwrap_or_default());
        let s = &kept["summary"];
        note(format!(
            "checkup: {}. {}",
            text(&s["headline"]["text"]),
            text(&s["headline"]["detail"])
        ));
        for i in s["issues"].as_array().into_iter().flatten() {
            note(format!(
                "  {} {} {} | {}",
                text(&i["module"]),
                text(&i["code"]),
                text(&i["standing"]),
                text(&i["title"])
            ));
        }
        for e in kept["extras"].as_array().into_iter().flatten() {
            let value = e["value"].as_f64().map_or_else(|| text(&e["value"]), number);
            note(format!(
                "  {} = {value} {} | community definition, {}",
                text(&e["name"]),
                text(&e["unit"]),
                text(&e["verification"])
            ));
        }
    }
    Ok(out)
}

fn status(s: DtcStatus) -> &'static str {
    match s {
        DtcStatus::Confirmed => "confirmed",
        DtcStatus::Pending => "pending",
        DtcStatus::Permanent => "permanent",
    }
}

fn timeline(out: &mut String, start: Timestamp, events: &[SessionEvent]) {
    let mut asked_at = None;
    for event in events {
        let at = since(start, event.timestamp);
        let _ = match &event.kind {
            EventKind::AdapterRequest { command } => {
                asked_at = Some(at);
                writeln!(out, "> {command}")
            }
            EventKind::AdapterResponse { lines, elapsed_ms, classification, .. } => {
                for l in lines {
                    let _ = writeln!(out, "< {l}");
                }
                // After its reply and not before, so a reply spread over
                // several lines stays in one piece.
                let sent = asked_at.take().unwrap_or(at);
                writeln!(out, "# {sent:.3} s, {elapsed_ms} ms, {}", line(classification))
            }
            EventKind::ToolInvoked { tool, initiator, .. } => {
                writeln!(out, "# {at:.3} s, begin {} for {}", line(tool), line(initiator))
            }
            EventKind::ToolCompleted { tool, success, execution_time_ms, warnings } => {
                let how = if *success { "done" } else { "failed" };
                let mut codes = warnings.clone();
                codes.sort();
                codes.dedup();
                let warned = match codes.is_empty() {
                    true => String::new(),
                    false => format!(", warnings: {}", line(&codes.join(" "))),
                };
                let tool = line(tool);
                writeln!(out, "# {at:.3} s, {how} {tool} after {execution_time_ms} ms{warned}")
            }
            EventKind::ConnectionStateChanged { to, .. } => {
                writeln!(out, "# {at:.3} s, connection {}", to.name())
            }
            EventKind::ModuleDiscovered { module_key, .. } => {
                writeln!(out, "# {at:.3} s, found {}", line(module_key))
            }
            EventKind::DtcRead { module_key, code, status: s } => {
                let (module, code) = (line(module_key), line(code));
                writeln!(out, "# {at:.3} s, code {code} {} in {module}", status(*s))
            }
            EventKind::FaultListCutOff { module_key, announced, received } => writeln!(
                out,
                "# {at:.3} s, fault list of {} cut off: {received} of {announced} bytes",
                line(module_key)
            ),
            // The code and not the message, which can name the Bluetooth
            // address of the adapter.
            EventKind::AdapterFailure { command, error } => writeln!(
                out,
                "# {at:.3} s, failure {} at {}",
                serde_json::to_value(error.code)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from))
                    .unwrap_or_default(),
                line(command.as_deref().unwrap_or("no command"))
            ),
            EventKind::SafetyDecision { operation, allowed: false, reason, .. } => writeln!(
                out,
                "# {at:.3} s, not allowed: {}, {}",
                line(operation),
                line(reason.as_deref().unwrap_or("no reason given"))
            ),
            EventKind::ConfigWrite { feature_id, module, did, reply, outcome, .. } => writeln!(
                out,
                "# {at:.3} s, setting {} on {} ({}): {}, {}",
                line(feature_id),
                line(module),
                line(did),
                line(reply),
                line(outcome)
            ),
            EventKind::SessionEnded => writeln!(out, "# {at:.3} s, ended"),
            _ => Ok(()),
        };
    }
}
