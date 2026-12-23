//! One answer from everything a checkup read, without a model.
//!
//! The reads return what the car said, computer by computer. A person who has
//! just plugged in wants to know what is wrong, which of it matters first and
//! what to do about it. This works that out by rules, so it is there with no
//! model set up, no network and no waiting, and so it says the same thing twice.
//!
//! What it will not do is call a car sound. A clean result is "no fault codes in
//! the computers that answered", and the ones that did not answer are counted
//! beside it.

use crate::service::DiagnosticService;
use aim_decoders::next_steps::{Advice, NextSteps};
use aim_types::{ToolResult, Warning};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// Where a fault stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Happening now, or confirmed by the car's own tests.
    Active,
    /// Seen once; the car is waiting to see it again.
    Pending,
    /// Kept from before, and not happening now.
    Stored,
}

/// What a fault is about, in the order it is worth looking at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// Brakes, steering, airbags.
    Safety,
    /// Engine, transmission, emissions.
    Drive,
    /// Everything else in the car.
    Comfort,
    /// One computer not hearing from another.
    Network,
}

/// One problem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    /// The code as the module gave it, e.g. `C1001-78`.
    pub code: String,
    /// The module that reported it.
    pub module: String,
    /// What that module is called.
    pub module_name: String,
    /// The problem in a few words.
    pub title: String,
    /// How the part failed, when the code says.
    pub failure_type: Option<String>,
    /// Whether it is happening now.
    pub standing: Standing,
    /// What it is about.
    pub area: Area,
    /// The car asks for a warning light for it.
    pub warning_light: bool,
    /// Not there at the checkup before this one.
    #[serde(default)]
    pub new: bool,
    /// When it was read, if that was at an earlier checkup.
    #[serde(default)]
    pub read_earlier: Option<String>,
    /// What it means and what to do about it.
    pub advice: Advice,
    /// The coarse part of the car it is in.
    #[serde(default)]
    pub region: Value,
    /// The kind of part it is about, when the standard names one.
    #[serde(default)]
    pub part: Value,
}

/// How a result should look before it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// No codes in what answered.
    Ok,
    /// Only old notes, or nothing could be read.
    Info,
    /// Something is active.
    Caution,
    /// Something active is about brakes, steering or airbags, or the car is
    /// asking for a warning light.
    Serious,
}

/// The one-line answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headline {
    /// How it should look.
    pub tone: Tone,
    /// The answer.
    pub text: String,
    /// What it covers, and what it does not.
    pub detail: String,
}

/// The result of a checkup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// When it was read.
    pub taken_at: String,
    /// Whether every computer was asked.
    pub complete: bool,
    /// The answer in one line.
    pub headline: Headline,
    /// The problems, the one to look at first at the front.
    pub issues: Vec<Issue>,
    /// Computers that reported their faults.
    pub computers: usize,
    /// Computers that answered but did not share their faults.
    pub silent: usize,
    /// The engine light, when a module said.
    pub engine_light: Option<bool>,
    /// Codes from the checkup before that are no longer there.
    #[serde(default)]
    pub gone: Vec<String>,
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// The two-byte code a three-byte one is built on: `C1001-78` is `C1001`.
fn base(code: &str) -> &str {
    code.split('-').next().unwrap_or(code)
}

fn failure_byte(code: &str) -> Option<u8> {
    let (_, byte) = code.split_once('-')?;
    u8::from_str_radix(byte, 16).ok().filter(|b| *b != 0)
}

/// A module's name for a sentence: without the abbreviation in brackets, and
/// without "Module at", which says nothing to somebody reading a result.
fn plain_name(name: &str, address: &str) -> String {
    let short = name.split(" (").next().unwrap_or(name).trim();
    if short.is_empty() || short.starts_with("Module at") || short.starts_with("OBD module at") {
        return format!("Computer {address}");
    }
    short.to_string()
}

/// What a fault is about.
///
/// The module comes first and the letter second. `C` is "chassis", which covers
/// brakes and also a parking camera: a camera's `C1001-78` was once reported
/// as a serious chassis fault on the strength of the letter alone.
fn area(code: &str, module_name: &str) -> Area {
    let name = module_name.to_lowercase();
    let is = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if code.starts_with('U') {
        return Area::Network;
    }
    if is(&["brake", "abs", "steering", "airbag", "restraint", "stability"]) {
        return Area::Safety;
    }
    if code.starts_with('P') || is(&["engine", "powertrain", "transmission", "transfer case"]) {
        return Area::Drive;
    }
    // Only where the module did not say what it is. C00xx is wheel speed and
    // brakes and B00xx is airbags, in the standard's own part of the table.
    let unnamed = module_name.starts_with("Computer ");
    if unnamed && (code.starts_with("C00") || code.starts_with("B00")) {
        return Area::Safety;
    }
    Area::Comfort
}

/// A name in the middle of a sentence. `NOx sensor` keeps its capitals.
fn lower_first(name: &str) -> String {
    let mut chars = name.chars();
    match (chars.next(), chars.clone().next()) {
        (Some(first), Some(second)) if !second.is_uppercase() => {
            first.to_lowercase().collect::<String>() + chars.as_str()
        }
        _ => name.to_string(),
    }
}

/// Where a fault is, for a title, when that is all the standard says of it.
fn place(region: &Value) -> Option<&'static str> {
    Some(match region.as_str()? {
        "engine_bay" => "in the engine bay",
        "exhaust" => "in the exhaust",
        "fuel_system" => "in the fuel system",
        "transmission" => "in the transmission",
        "cabin" => "inside the car",
        "wheels" => "at the wheels, brakes or suspension",
        "electrical" => "in the battery and charging system",
        _ => return None,
    })
}

struct Builder<'a> {
    steps: &'a NextSteps,
    names: BTreeMap<String, (String, String)>,
    issues: Vec<Issue>,
}

impl Builder<'_> {
    fn name_of(&self, module: &str) -> String {
        match self.names.get(module) {
            Some((name, address)) => plain_name(name, address),
            None => plain_name("", module.rsplit('_').next().unwrap_or(module)),
        }
    }

    fn add(&mut self, module: &str, fault: &Value, standing: Standing, warning_light: bool) {
        let Some(code) = text(&fault["code"]) else { return };
        // The same fault told twice, once by each way of asking. The one with
        // the failure type says more, and the more active of the two is true.
        if let Some(i) =
            self.issues.iter().position(|i| i.module == module && base(&i.code) == base(&code))
        {
            let same = &self.issues[i];
            let distinct = failure_byte(&same.code).is_some()
                && failure_byte(&code).is_some()
                && same.code != code;
            if !distinct {
                let more_active = standing == Standing::Active && same.standing != Standing::Active;
                if more_active || (warning_light && !same.warning_light) {
                    let light = warning_light || same.warning_light;
                    let active = more_active || same.standing == Standing::Active;
                    let mut advice = self.steps.advice(failure_byte(&same.code), active, light);
                    if active && same.area == Area::Safety {
                        self.steps.put_safety_first(&mut advice);
                    }
                    let same = &mut self.issues[i];
                    same.warning_light = light;
                    if more_active {
                        same.standing = Standing::Active;
                    }
                    same.advice = advice;
                }
                return;
            }
        }
        let module_name = self.name_of(module);
        let failure_type = text(&fault["failure_type"]);
        let title = match (text(&fault["description"]), &failure_type) {
            (Some(d), _) => d,
            (None, Some(f)) => format!("{module_name}: {f}"),
            (None, None) => match (text(&fault["part"]["name"]), place(&fault["region"])) {
                (Some(part), _) => format!("Fault with the {}", lower_first(&part)),
                (None, Some(place)) => format!("Fault {place}"),
                (None, None) => format!("{module_name} reported {code}"),
            },
        };
        let active = standing == Standing::Active;
        let area = area(&code, &module_name);
        let mut advice = self.steps.advice(failure_byte(&code), active, warning_light);
        if active && area == Area::Safety {
            self.steps.put_safety_first(&mut advice);
        }
        self.issues.push(Issue {
            area,
            advice,
            code,
            module: module.to_string(),
            module_name,
            title,
            failure_type,
            standing,
            warning_light,
            new: false,
            read_earlier: None,
            region: fault["region"].clone(),
            part: fault["part"].clone(),
        });
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What was read, for [`summarise`].
#[derive(Debug, Default)]
pub struct Reads<'a> {
    /// The full scan, when one ran.
    pub full_scan: Option<&'a ToolResult>,
    /// Stored, pending and permanent codes from the emissions modules.
    pub codes: Option<&'a ToolResult>,
    /// Emissions readiness, for the engine light.
    pub readiness: Option<&'a ToolResult>,
    /// Module key to name and address.
    pub names: BTreeMap<String, (String, String)>,
}

/// Turn what was read into one answer.
///
/// `previous` is the last complete checkup of this car. It says what is new,
/// what is gone, and stands in for the computers not asked this time.
pub fn summarise(reads: &Reads<'_>, previous: Option<&Summary>, steps: &NextSteps) -> Summary {
    let mut b = Builder { steps, names: reads.names.clone(), issues: Vec::new() };
    let mut reported: BTreeSet<String> = BTreeSet::new();
    let mut answered: BTreeSet<String> = BTreeSet::new();

    let scan = reads.full_scan.filter(|r| r.success).and_then(|r| r.data.as_ref());
    for module in scan.and_then(|d| d["modules"].as_array()).into_iter().flatten() {
        let Some(key) = text(&module["module_key"]) else { continue };
        if let (Some(name), Some(address)) = (text(&module["name"]), text(&module["address"])) {
            b.names.insert(key.clone(), (name, address));
        }
        answered.insert(key.clone());
        if module["note"].is_null() {
            reported.insert(key.clone());
        }
        for fault in module["faults"].as_array().into_iter().flatten() {
            let light = fault["warning_lamp"].as_bool().unwrap_or(false);
            let standing = match (fault["failing_now"].as_bool(), fault["confirmed"].as_bool()) {
                (Some(true), _) => Standing::Active,
                _ if light => Standing::Active,
                (_, Some(false)) => Standing::Pending,
                _ => Standing::Stored,
            };
            b.add(&key, fault, standing, light);
        }
    }

    let codes = reads.codes.filter(|r| r.success);
    if let Some(data) = codes.and_then(|r| r.data.as_ref()) {
        // A module that did not report is named in a warning, by its key.
        let failed: Vec<&Warning> = codes
            .map(|r| {
                r.warnings.iter().filter(|w| w.code == "module_did_not_report_codes").collect()
            })
            .unwrap_or_default();
        for key in data["modules_read"].as_array().into_iter().flatten().filter_map(text) {
            answered.insert(key.clone());
            if !failed.iter().any(|w| w.message.starts_with(&format!("{key} "))) {
                reported.insert(key);
            }
        }
        for dtc in data["dtcs"].as_array().into_iter().flatten() {
            let Some(module) = text(&dtc["module"]) else { continue };
            // Service 03 is what the car has confirmed and lights the lamp for.
            // A permanent code outlives its repair until the car has tested
            // itself again, so on its own it is a note and not a fault.
            // A module asked over UDS says for each whether it is happening now,
            // and then that is the answer.
            let light = dtc["warning_lamp"].as_bool().unwrap_or(false);
            let standing = match (dtc["status"].as_str(), dtc["failing_now"].as_bool()) {
                (_, Some(true)) => Standing::Active,
                _ if light => Standing::Active,
                (Some("confirmed"), None) => Standing::Active,
                (Some("pending"), _) => Standing::Pending,
                _ => Standing::Stored,
            };
            b.add(&module, dtc, standing, light);
        }
    }

    // One flag inside the monitor status, from every module that keeps it. Any
    // one of them asking for the light is the light being on.
    let lights: Vec<bool> = reads
        .readiness
        .filter(|r| r.success)
        .iter()
        .flat_map(|r| &r.values)
        .filter_map(|v| match &v.value {
            aim_types::Value::Flags(flags) => flags.iter().find(|f| f.id == "mil_on"),
            _ => None,
        })
        .map(|f| f.set)
        .collect();
    let engine_light = (!lights.is_empty()).then(|| lights.contains(&true));

    let complete = scan.is_some_and(|d| d["stopped"].as_bool() != Some(true));
    // Known from an earlier visit, and silent on this one.
    let quiet: BTreeMap<String, String> = scan
        .and_then(|d| d["quiet"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|q| {
            let key = text(&q["module_key"])?;
            Some((key.clone(), text(&q["name"]).unwrap_or(key)))
        })
        .collect();
    let mut gone = Vec::new();
    if let Some(prev) = previous {
        let known = |i: &Issue| {
            prev.issues.iter().any(|p| p.module == i.module && base(&p.code) == base(&i.code))
        };
        for issue in &mut b.issues {
            issue.new = !known(issue);
        }
        for old in &prev.issues {
            if answered.contains(&old.module) {
                let still = b
                    .issues
                    .iter()
                    .any(|i| i.module == old.module && base(&i.code) == base(&old.code));
                if !still && reported.contains(&old.module) {
                    gone.push(old.code.clone());
                }
            } else if !complete || quiet.contains_key(&old.module) {
                let when = old.read_earlier.clone().unwrap_or_else(|| prev.taken_at.clone());
                b.issues.push(Issue { new: false, read_earlier: Some(when), ..old.clone() });
            }
        }
    }

    let order = |i: &Issue| {
        let standing = match i.standing {
            Standing::Active => 0,
            Standing::Pending => 1,
            Standing::Stored => 2,
        };
        (standing, !i.warning_light, i.area, !i.new, i.code.clone())
    };
    b.issues.sort_by_key(order);

    let computers = reported.len();
    let silent = answered.len() - computers;
    let mut headline = headline(&b.issues, computers, silent, complete, engine_light, previous);
    if !quiet.is_empty() {
        let names: Vec<&str> = quiet.values().map(String::as_str).collect();
        headline.detail.push_str(&format!(" No answer this time from: {}.", names.join(", ")));
    }
    Summary {
        taken_at: aim_types::now().to_rfc3339(),
        complete,
        headline,
        issues: b.issues,
        computers,
        silent,
        engine_light,
        gone,
    }
}

fn headline(
    issues: &[Issue],
    computers: usize,
    silent: usize,
    complete: bool,
    engine_light: Option<bool>,
    previous: Option<&Summary>,
) -> Headline {
    let active = issues.iter().filter(|i| i.standing == Standing::Active).count();
    let other = issues.len() - active;
    let serious = engine_light == Some(true)
        || issues
            .iter()
            .any(|i| i.standing == Standing::Active && (i.warning_light || i.area == Area::Safety));

    let (tone, text) = if computers == 0 && issues.is_empty() {
        (Tone::Info, String::from("Could not read this car's faults"))
    } else if active > 0 {
        let mut text = plural(active, "active problem", "active problems");
        if other > 0 {
            text.push_str(&format!(", {}", plural(other, "old note", "old notes")));
        }
        (if serious { Tone::Serious } else { Tone::Caution }, text)
    } else if engine_light == Some(true) {
        (Tone::Serious, String::from("The engine light is on"))
    } else if other > 0 {
        (Tone::Info, format!("No active problems, {}", plural(other, "old note", "old notes")))
    } else {
        (Tone::Ok, String::from("No fault codes found"))
    };

    let mut detail = if computers == 0 {
        String::from("None of its computers shared a fault list.")
    } else {
        format!("{} checked.", plural(computers, "computer", "computers"))
    };
    if silent > 0 {
        let whose = if silent == 1 { "its" } else { "their" };
        detail.push_str(&format!(" {silent} more did not share {whose} faults."));
    }
    if !complete {
        detail.push_str(match previous {
            Some(_) => " The rest is from the last full checkup.",
            None => " The rest of the car has not been checked yet.",
        });
    }
    Headline { tone, text, detail }
}

/// A meaning worth showing among community readings, and what is plausible.
struct Extra {
    metric: &'static str,
    label: &'static str,
    unit: &'static str,
    low: f64,
    high: f64,
}

/// Lowest and highest are what a working car could show, in `unit`. They catch
/// a definition that fits the reply and means something else: `0`, `255` and
/// `-40` are what an empty byte turns into.
const EXTRAS: [Extra; 10] = [
    Extra { metric: "odometer", label: "Odometer", unit: "km", low: 1.0, high: 2_000_000.0 },
    Extra {
        metric: "frontLeftTirePressure",
        label: "Front left tire",
        unit: "kPa",
        low: 40.0,
        high: 900.0,
    },
    Extra {
        metric: "frontRightTirePressure",
        label: "Front right tire",
        unit: "kPa",
        low: 40.0,
        high: 900.0,
    },
    Extra {
        metric: "rearLeftTirePressure",
        label: "Rear left tire",
        unit: "kPa",
        low: 40.0,
        high: 900.0,
    },
    Extra {
        metric: "rearRightTirePressure",
        label: "Rear right tire",
        unit: "kPa",
        low: 40.0,
        high: 900.0,
    },
    Extra {
        metric: "transmissionFluidTemperature",
        label: "Transmission fluid",
        unit: "degC",
        low: -39.0,
        high: 180.0,
    },
    Extra {
        metric: "engineOilTemperature",
        label: "Engine oil",
        unit: "degC",
        low: -39.0,
        high: 180.0,
    },
    Extra {
        metric: "starterBatteryStateOfCharge",
        label: "Battery charge",
        unit: "%",
        low: 1.0,
        high: 100.0,
    },
    Extra { metric: "starterBatteryVoltage", label: "Battery", unit: "V", low: 6.0, high: 16.5 },
    Extra { metric: "fuelRange", label: "Range left", unit: "km", low: 1.0, high: 2_500.0 },
];

/// A value in the unit this app uses for its kind, from the names OBDb uses.
fn in_our_unit(value: f64, unit: &str, wanted: &str) -> Option<f64> {
    Some(match (unit, wanted) {
        ("kilometers", "km")
        | ("kilopascal", "kPa")
        | ("celsius", "degC")
        | ("percent", "%")
        | ("volts", "V") => value,
        ("miles", "km") => value * 1.609_344,
        ("psi", "kPa") => value * 6.894_757,
        ("bars", "kPa") => value * 100.0,
        ("fahrenheit", "degC") => (value - 32.0) / 1.8,
        _ => return None,
    })
}

/// The most definitions tried for one meaning.
const TRIES_PER_READING: usize = 3;
/// The most requests and the longest time spent on extra readings.
const EXTRA_REQUESTS: usize = 30;
const EXTRA_TIME: Duration = Duration::from_secs(45);

impl DiagnosticService {
    /// What [`DiagnosticService::read_extras`] does once it is allowed to.
    pub(crate) fn read_extras_inner(&mut self, only: Option<&BTreeSet<String>>) -> Vec<Value> {
        if !self.capabilities_are_can() {
            return Vec::new();
        }
        let here = self.request_addresses();
        let wide = self.is_29_bit();
        let context = self.knowledge_context();
        let mut wanted = Vec::new();
        for extra in &EXTRAS {
            let mut tries = 0;
            for found in
                aim_decoders::KnowledgeProvider::signals(&self.decoders().catalog, &context)
            {
                let command = found.answer.command;
                let Some(signal) = command
                    .signals
                    .iter()
                    .find(|s| s.suggested_metric.as_deref() == Some(extra.metric))
                    .filter(|s| only.is_none_or(|o| o.contains(&s.id)))
                else {
                    continue;
                };
                let known = command.request_address(wide).is_some_and(|a| here.contains(&a));
                if !known || tries == TRIES_PER_READING {
                    continue;
                }
                tries += 1;
                wanted.push((
                    extra,
                    command.clone(),
                    signal.clone(),
                    found.source.clone(),
                    found.authority.as_str(),
                ));
            }
        }

        let started = Instant::now();
        let mut replies: BTreeMap<String, Option<(Vec<u8>, String)>> = BTreeMap::new();
        let mut have = BTreeSet::new();
        let mut out = Vec::new();
        for (extra, command, signal, source, authority) in wanted {
            if have.contains(extra.metric) {
                continue;
            }
            let question = format!("{} {}", command.hdr, command.describe());
            if !replies.contains_key(&question) {
                if replies.len() == EXTRA_REQUESTS
                    || started.elapsed() > EXTRA_TIME
                    || self.scan_monitor().stop_requested()
                {
                    break;
                }
                // Silence and a refusal are the common answers to a question
                // written for another car, and neither is a fault.
                let reply = self.ask_catalog_command(&command).unwrap_or(None);
                replies.insert(question.clone(), reply);
            }
            let Some(Some((data, module))) = replies.get(&question) else { continue };
            let Some(reading) = signal.decode(data, 0) else { continue };
            if reading.no_data || reading.out_of_stated_range {
                continue;
            }
            let value =
                in_our_unit(reading.value, reading.unit.as_deref().unwrap_or(""), extra.unit)
                    .filter(|v| (extra.low..=extra.high).contains(v));
            let Some(value) = value else { continue };
            have.insert(extra.metric);
            out.push(json!({
                "id": extra.metric,
                "name": extra.label,
                "value": value,
                "unit": extra.unit,
                "module": module,
                "signal_id": reading.id,
                "from_catalog": source,
                "authority": authority,
                "verification": "unverified",
            }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_types::SessionId;

    fn result(tool: &str, data: Value) -> ToolResult {
        ToolResult::success(tool, SessionId::new(), "x", 1).with_data(data)
    }

    fn fault(code: &str, failing: bool, light: bool, description: Option<&str>) -> Value {
        let kind =
            code.split_once('-').and_then(|(_, b)| u8::from_str_radix(b, 16).ok()).and_then(|b| {
                aim_decoders::failure_types::FailureTypes::standard()
                    .unwrap()
                    .meaning(b)
                    .map(String::from)
            });
        json!({ "code": code, "description": description, "failure_type": kind,
                "failing_now": failing, "confirmed": true, "warning_lamp": light })
    }

    fn module(key: &str, name: &str, faults: Vec<Value>) -> Value {
        json!({ "module_key": key, "address": key.rsplit('_').next(), "name": name,
                "faults": faults, "note": null })
    }

    fn scan(modules: Vec<Value>) -> ToolResult {
        result("scan_all_modules", json!({ "modules": modules, "stopped": false }))
    }

    fn sum(
        full: Option<&ToolResult>,
        codes: Option<&ToolResult>,
        prev: Option<&Summary>,
    ) -> Summary {
        let reads = Reads { full_scan: full, codes, ..Default::default() };
        summarise(&reads, prev, &NextSteps::standard().unwrap())
    }

    /// The report that started this: a camera to calibrate, called a serious
    /// chassis fault because its code begins with C.
    #[test]
    fn a_camera_out_of_line_is_named_and_is_not_a_brake_fault() {
        let full = scan(vec![
            module("ECU_7E8", "Powertrain control module (PCM)", vec![]),
            module(
                "BUS2_7B9",
                "Parking camera module (IPMB)",
                vec![fault("C1001-78", true, false, None)],
            ),
        ]);
        let s = sum(Some(&full), None, None);
        assert_eq!(s.headline.text, "1 active problem");
        assert_eq!(s.headline.tone, Tone::Caution);
        assert_eq!(s.headline.detail, "2 computers checked.");
        assert_eq!(s.issues[0].title, "Parking camera module: alignment or adjustment incorrect");
        assert_eq!(s.issues[0].area, Area::Comfort);
        assert!(s.issues[0].advice.steps.iter().any(|t| t.contains("calibration")));
    }

    #[test]
    fn what_is_active_and_about_brakes_comes_first() {
        let full = scan(vec![
            module(
                "ECU_7E8",
                "Powertrain control module (PCM)",
                vec![fault("P2463-00", true, false, Some("Soot"))],
            ),
            module(
                "ECU_768",
                "Module at 768",
                vec![
                    fault("U0121-87", false, false, Some("Lost ABS")),
                    fault("C0035-00", true, false, None),
                ],
            ),
            module(
                "BUS2_748",
                "Driver door module (DDM)",
                vec![fault("B1C09-13", true, false, None)],
            ),
        ]);
        let s = sum(Some(&full), None, None);
        let codes: Vec<&str> = s.issues.iter().map(|i| i.code.as_str()).collect();
        assert_eq!(codes, ["C0035-00", "P2463-00", "B1C09-13", "U0121-87"]);
        assert_eq!(s.headline.text, "3 active problems, 1 old note");
        assert_eq!(s.headline.tone, Tone::Serious);
        assert_eq!(s.issues[0].title, "Computer 768 reported C0035-00");
        assert!(s.issues[0].advice.steps[0].contains("brakes, steering or airbags"));
        assert!(!s.issues[1].advice.steps[0].contains("airbags"));
    }

    /// With no words for the code, where the standard puts it is still something.
    #[test]
    fn a_fault_nobody_described_is_named_by_its_part_or_its_place() {
        let mut placed = fault("C0035-00", true, false, None);
        placed["region"] = json!("wheels");
        let mut part = fault("P2200-00", true, false, None);
        part["part"] = json!({ "name": "NOx sensor" });
        let s = sum(
            Some(&scan(vec![module("ECU_768", "Module at 768", vec![placed, part])])),
            None,
            None,
        );
        assert_eq!(s.issues[0].title, "Fault at the wheels, brakes or suspension");
        assert_eq!(s.issues[1].title, "Fault with the NOx sensor");
    }

    /// Asked two ways, an engine module gives the same fault twice.
    #[test]
    fn one_fault_told_twice_is_one_problem() {
        let full = scan(vec![module(
            "ECU_7E8",
            "Engine",
            vec![fault("P0420-00", false, false, Some("Catalyst"))],
        )]);
        let codes = result(
            "read_dtcs",
            json!({ "modules_read": ["ECU_7E8"], "dtcs": [
                { "code": "P0420", "status": "confirmed", "module": "ECU_7E8", "description": "Catalyst" },
                { "code": "P0420", "status": "permanent", "module": "ECU_7E8", "description": "Catalyst" },
            ]}),
        );
        let s = sum(Some(&full), Some(&codes), None);
        assert_eq!(s.issues.len(), 1);
        assert_eq!(s.issues[0].standing, Standing::Active);
        assert!(!s.issues[0].advice.means.contains("not happening right now"));
    }

    /// Two ways of failing at once are two problems.
    #[test]
    fn the_same_code_failing_two_ways_is_kept_as_two() {
        let full = scan(vec![module(
            "ECU_1",
            "Seat",
            vec![fault("B1234-11", true, false, None), fault("B1234-13", true, false, None)],
        )]);
        assert_eq!(sum(Some(&full), None, None).issues.len(), 2);
    }

    #[test]
    fn clean_never_claims_more_than_was_asked() {
        let mut quiet = module("BUS2_7A7", "Radio", vec![]);
        quiet["note"] = json!("declined");
        let full = scan(vec![module("ECU_7E8", "Engine", vec![]), quiet]);
        let s = sum(Some(&full), None, None);
        assert_eq!(s.headline.tone, Tone::Ok);
        assert_eq!(s.headline.text, "No fault codes found");
        assert_eq!(s.headline.detail, "1 computer checked. 1 more did not share its faults.");

        let codes = result("read_dtcs", json!({ "modules_read": ["ECU_7E8"], "dtcs": [] }));
        let quick = sum(None, Some(&codes), None);
        assert!(!quick.complete);
        assert!(quick.headline.detail.ends_with("The rest of the car has not been checked yet."));

        let none = sum(None, None, None);
        assert_eq!(none.headline.text, "Could not read this car's faults");
        assert_eq!(none.headline.tone, Tone::Info);
    }

    #[test]
    fn the_next_visit_says_what_is_new_and_what_is_gone() {
        let before = sum(
            Some(&scan(vec![
                module("ECU_7E8", "Engine", vec![fault("P0420-00", true, false, Some("Catalyst"))]),
                module("BUS2_7B9", "Camera", vec![fault("C1001-78", true, false, None)]),
            ])),
            None,
            None,
        );
        assert!(
            before.issues.iter().all(|i| !i.new),
            "a first checkup has nothing to compare with"
        );

        let after = sum(
            Some(&scan(vec![
                module("ECU_7E8", "Engine", vec![fault("P0171-00", true, false, Some("Lean"))]),
                module("BUS2_7B9", "Camera", vec![fault("C1001-78", true, false, None)]),
            ])),
            None,
            Some(&before),
        );
        assert_eq!(after.gone, ["P0420-00"]);
        let new: Vec<&str> =
            after.issues.iter().filter(|i| i.new).map(|i| i.code.as_str()).collect();
        assert_eq!(new, ["P0171-00"]);
    }

    /// Connecting for a drive asks only the engine's computers. What the last
    /// full checkup found elsewhere is still shown, with its date.
    #[test]
    fn a_quick_look_keeps_what_the_last_full_one_found_elsewhere() {
        let before = sum(
            Some(&scan(vec![
                module("ECU_7E8", "Engine", vec![fault("P0420-00", true, false, Some("Catalyst"))]),
                module("BUS2_7B9", "Camera", vec![fault("C1001-78", true, false, None)]),
            ])),
            None,
            None,
        );
        let codes = result("read_dtcs", json!({ "modules_read": ["ECU_7E8"], "dtcs": [] }));
        let s = sum(None, Some(&codes), Some(&before));
        assert_eq!(s.issues.len(), 1);
        assert_eq!(s.issues[0].code, "C1001-78");
        assert_eq!(s.issues[0].read_earlier.as_deref(), Some(before.taken_at.as_str()));
        assert_eq!(s.gone, ["P0420-00"]);
        assert!(s.headline.detail.ends_with("The rest is from the last full checkup."));
    }

    /// The short look reads a brake module over UDS as well, and an old note
    /// there is as old as it is in the full one.
    #[test]
    fn an_old_note_is_old_whichever_way_it_was_read() {
        let read = |failing: bool| {
            let codes = result(
                "read_dtcs",
                json!({ "modules_read": ["ECU_768"], "dtcs": [
                    { "code": "U0121-87", "status": "confirmed", "module": "ECU_768",
                      "failing_now": failing, "warning_lamp": false },
                ]}),
            );
            sum(None, Some(&codes), None).issues[0].standing
        };
        assert_eq!(read(false), Standing::Stored);
        assert_eq!(read(true), Standing::Active);
    }

    #[test]
    fn a_stopped_scan_is_not_a_complete_one() {
        let mut full = scan(vec![module("ECU_7E8", "Engine", vec![])]);
        full.data.as_mut().unwrap()["stopped"] = json!(true);
        assert!(!sum(Some(&full), None, None).complete);
    }

    #[test]
    fn a_reading_is_turned_into_this_apps_unit_or_not_shown() {
        assert!((in_our_unit(52.8, "psi", "kPa").unwrap() - 364.04).abs() < 0.01);
        assert!((in_our_unit(100.0, "miles", "km").unwrap() - 160.9344).abs() < 1e-6);
        assert_eq!(in_our_unit(2.5, "bars", "kPa"), Some(250.0));
        assert_eq!(in_our_unit(1.0, "furlongs", "km"), None);
    }
}
