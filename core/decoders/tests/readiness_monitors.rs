//! SAE J1979 readiness monitors, decoded from Mode 01 PID 01.
//!
//! This is the most useful PID on the bus for a used-car buyer. Clearing the
//! trouble codes also resets every monitor to "not complete", and they only
//! finish again after the car has been driven through the right conditions —
//! usually 50-100 miles. So no stored codes plus incomplete monitors means the
//! codes were very likely cleared shortly before the viewing.
//!
//! The bit polarity is the part worth pinning down: byte C says a monitor is
//! *supported*, byte D says it is *not complete*. Reading either backwards
//! would invert the conclusion and tell a buyer a car is fine when it is hiding
//! something, which is the worst failure this project can have.

use aim_decoders::DecoderSet;
use aim_types::{Timestamp, Value};

/// Assert one flag, naming what it means. The supported/incomplete pairing is
/// the whole point of these tests, so both polarities are asserted explicitly
/// rather than only the true cases.
#[track_caller]
fn flag(m: &std::collections::BTreeMap<String, bool>, id: &str, expected: bool) {
    let actual = *m.get(id).unwrap_or_else(|| panic!("{id} was not decoded"));
    assert!(actual == expected, "{id} should be {expected}, decoded as {actual}");
}

/// Decode PID 01 from its four payload bytes and return the flags by id.
fn monitors(a: u8, b: u8, c: u8, d: u8) -> std::collections::BTreeMap<String, bool> {
    let decoders = DecoderSet::generic_obd().unwrap();
    let values = decoders
        .pids
        .decode(0x01, 0x01, &[a, b, c, d], Timestamp::from_unix_millis(0))
        .expect("PID 01 should decode");
    let flags = values
        .iter()
        .find_map(|v| match &v.value {
            Value::Flags(f) => Some(f),
            _ => None,
        })
        .expect("PID 01 should produce a flag set");
    flags.iter().map(|f| (f.id.clone(), f.set)).collect()
}

#[test]
fn a_car_that_has_finished_all_its_monitors_reads_as_ready() {
    // Every monitor supported (C = 0xFF), none incomplete (D = 0x00).
    // MIL off, no codes.
    let m = monitors(0x00, 0x07, 0xFF, 0x00);

    flag(&m, "mil_on", false);
    flag(&m, "catalyst_supported", true);
    flag(&m, "o2_sensor_supported", true);
    // Nothing incomplete: this car has been driven and its self-tests passed.
    flag(&m, "catalyst_incomplete", false);
    flag(&m, "evap_incomplete", false);
    flag(&m, "o2_sensor_incomplete", false);
}

#[test]
fn a_car_whose_codes_were_just_cleared_reads_as_not_ready() {
    // The signature of a recent clear: monitors supported but not yet complete.
    let m = monitors(0x00, 0x77, 0xFF, 0xFF);

    flag(&m, "mil_on", false); //"no lamp, which is what makes this deceptive"
    flag(&m, "catalyst_supported", true);
    flag(&m, "catalyst_incomplete", true); //"not finished since the clear"
    flag(&m, "evap_incomplete", true);
    flag(&m, "misfire_incomplete", true);
    flag(&m, "fuel_incomplete", true);
}

#[test]
fn supported_and_incomplete_are_not_confused() {
    // A vehicle that supports only the catalyst monitor (C bit 0), and has
    // completed it (D = 0). Everything else is simply not fitted.
    let m = monitors(0x00, 0x00, 0x01, 0x00);

    flag(&m, "catalyst_supported", true);
    flag(&m, "catalyst_incomplete", false);
    // Not supported at all - which must never be presented as "ready".
    flag(&m, "evap_supported", false);
    flag(&m, "secondary_air_supported", false);
    flag(&m, "egr_supported", false);
}

#[test]
fn the_warning_lamp_and_code_count_come_from_byte_a() {
    // Bit 7 set means the lamp is lit; the low seven bits are the code count.
    let m = monitors(0x83, 0x00, 0x00, 0x00);
    flag(&m, "mil_on", true);

    let decoders = DecoderSet::generic_obd().unwrap();
    let values = decoders
        .pids
        .decode(0x01, 0x01, &[0x83, 0x00, 0x00, 0x00], Timestamp::from_unix_millis(0))
        .unwrap();
    let count =
        values.iter().find(|v| v.signal_id == "dtc_count").expect("dtc_count should be derived");
    assert_eq!(count.value, Value::Number(3.0), "0x83 is the lamp plus three codes");
}

#[test]
fn engine_type_is_reported_because_it_changes_what_bytes_c_and_d_mean() {
    // Byte B bit 3 distinguishes diesel from petrol, and the two use different
    // monitor names for the same bit positions.
    let petrol = monitors(0x00, 0x07, 0x00, 0x00);
    flag(&petrol, "compression_ignition", false);

    let diesel = monitors(0x00, 0x0F, 0x00, 0x00);
    flag(&diesel, "compression_ignition", true);
}

/// The same bits, under the names that are true of the engine that sent them.
///
/// A model reads the labels. It was given the petrol ones for a diesel F-250
/// and reported on that truck's oxygen sensors and catalyst monitors.
#[test]
fn a_diesel_gets_diesel_monitor_names_and_a_petrol_engine_does_not() {
    let labels = |b: u8| -> std::collections::BTreeMap<String, String> {
        let decoders = DecoderSet::generic_obd().unwrap();
        let values = decoders
            .pids
            .decode(0x01, 0x01, &[0x00, b, 0xEB, 0x00], Timestamp::from_unix_millis(0))
            .unwrap();
        match &values[0].value {
            Value::Flags(f) => f.iter().map(|f| (f.id.clone(), f.label.clone())).collect(),
            other => panic!("PID 01 decoded to {other:?}"),
        }
    };

    let diesel = labels(0x0F);
    assert_eq!(diesel["o2_heater_supported"], "Particulate filter monitoring supported");
    assert_eq!(
        diesel["heated_catalyst_supported"],
        "NOx / SCR aftertreatment monitoring supported"
    );
    assert_eq!(diesel["evap_supported"], "Not used on a diesel");
    assert!(diesel.values().all(|l| !l.contains("Oxygen")), "{diesel:?}");

    let petrol = labels(0x07);
    assert_eq!(petrol["o2_heater_supported"], "Oxygen sensor heater monitoring supported");
    assert_eq!(petrol["evap_supported"], "Evaporative system monitoring supported");
}

/// Decode PID 41, this drive cycle's monitors, and return the flags by id.
fn this_cycle(a: u8, b: u8, c: u8, d: u8) -> std::collections::BTreeMap<String, bool> {
    let decoders = DecoderSet::generic_obd().unwrap();
    let values = decoders
        .pids
        .decode(0x01, 0x41, &[a, b, c, d], Timestamp::from_unix_millis(0))
        .expect("PID 41 should decode");
    assert_eq!(values.len(), 1, "PID 41 derives nothing: {values:?}");
    assert_eq!(values[0].signal_id, "monitor_status_this_cycle");
    match &values[0].value {
        Value::Flags(f) => f.iter().map(|f| (f.id.clone(), f.set)).collect(),
        other => panic!("PID 41 decoded to {other:?}"),
    }
}

#[test]
fn this_drive_cycle_has_the_same_polarity_as_since_the_clear() {
    // Catalyst and evap may run today (C bits 0 and 2); evap has not finished
    // (D bit 2). Misfire enabled and done, fuel enabled and still running.
    let m = this_cycle(0x00, 0x23, 0x05, 0x04);

    flag(&m, "misfire_enabled", true);
    flag(&m, "misfire_incomplete", false);
    flag(&m, "fuel_enabled", true);
    flag(&m, "fuel_incomplete", true);
    flag(&m, "catalyst_enabled", true);
    flag(&m, "catalyst_incomplete", false);
    flag(&m, "evap_enabled", true);
    flag(&m, "evap_incomplete", true);
    flag(&m, "egr_enabled", false);
}

#[test]
fn this_drive_cycle_reads_nothing_from_byte_a() {
    // The lamp and the code count are PID 01's. Whatever byte A carries here,
    // PID 41 does not report a lamp, a count or an engine type.
    let m = this_cycle(0xFF, 0x08, 0x00, 0x00);
    for id in ["mil_on", "compression_ignition", "catalyst_supported"] {
        assert!(!m.contains_key(id), "PID 41 should not report {id}");
    }
    assert!(m.values().all(|set| !set), "nothing in B-D is set: {m:?}");
}

/// P0269 was read from a real vehicle and had no description. The whole
/// cylinder-contribution range is now catalogued, not just the reported code.
#[test]
fn the_cylinder_contribution_range_has_descriptions() {
    let catalog = aim_decoders::DtcCatalog::generic_sae().expect("catalogue loads");
    for code in ["P0263", "P0266", "P0269", "P0272", "P0275", "P0278", "P0281", "P0284"] {
        let info = catalog.describe(code).expect("decodes structurally");
        let d = info.description.unwrap_or_default();
        assert!(
            d.to_lowercase().contains("contribution"),
            "{code} should describe a cylinder contribution/balance fault, got {d:?}"
        );
    }
}
