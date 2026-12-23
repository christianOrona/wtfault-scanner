//! Deterministic virtual ECUs.
//!
//! [`VirtualVehicle`] answers OBD-II service requests the way a small network
//! of ECUs would: a broadcast request is answered by every module that
//! implements it, a physically addressed request by exactly one, and a request
//! for a PID nobody implements is answered by nobody — which is what produces
//! `NO DATA` at the adapter.
//!
//! # What is modelled and what is not
//!
//! The modelled truck is a 2019 F-250 with the 6.7 L diesel, but everything it
//! answers is **generic SAE J1979**: standard service 01/02/03/04/07/09/0A
//! requests at the standard ISO 15765-4 addresses `0x7E8`–`0x7EF`. No
//! Ford-specific module address, PID, or service is simulated, because none has
//! been validated by this project. The two modules besides the engine
//! controller are deliberately named by address rather than by guessed
//! function.
//!
//! The VIN is synthetic. Its check digit is valid so that the VIN decoder has
//! something real to verify, but it identifies no actual vehicle, and the core
//! deliberately does not infer model or trim from it.

use crate::scenario::{Scenario, ScenarioId};
use crate::state::{encode_pid, VehicleState};
use aim_protocols::{encode_supported_pids, Service};
use aim_types::DtcStatus;
use std::collections::BTreeMap;
use std::time::Instant;

/// A synthetic VIN with a valid SAE J272 check digit. Identifies no real
/// vehicle; see the module docs.
pub const SIMULATED_VIN: &str = "1FT7W2BT6KEC00001";

/// The VIN the simulated Honda reports: a 2023 Odyssey built in Alabama, with
/// a valid check digit and a zeroed serial.
pub const SIMULATED_HONDA_VIN: &str = "5FNRL6H72PB000001";

/// The VIN the simulated pre-CAN Toyota reports: a 2004, with a correct check
/// digit and a made-up serial.
pub const SIMULATED_TOYOTA_VIN: &str = "JTDBR32E240000001";

/// How the simulated vehicle tells the time.
#[derive(Debug, Clone)]
pub enum TimeSource {
    /// Simulated time advances a fixed step per request. Fully reproducible:
    /// the same sequence of requests always yields the same readings, which is
    /// what golden transcripts and the end-to-end test depend on.
    Ticks {
        /// Requests served so far.
        tick: u64,
        /// Simulated milliseconds per request.
        ms_per_tick: u64,
    },
    /// Simulated time follows the wall clock. Used when a human is watching a
    /// live-data graph and wants it to move at a believable rate.
    Wall {
        /// When the vehicle "started".
        started: Instant,
    },
}

impl TimeSource {
    /// The default deterministic clock: a quarter second of simulated time per
    /// request.
    pub fn deterministic() -> Self {
        TimeSource::Ticks { tick: 0, ms_per_tick: 250 }
    }

    /// A wall-clock source starting now.
    pub fn wall() -> Self {
        TimeSource::Wall { started: Instant::now() }
    }

    fn advance(&mut self) {
        if let TimeSource::Ticks { tick, .. } = self {
            *tick += 1;
        }
    }

    fn seconds(&self) -> f64 {
        match self {
            TimeSource::Ticks { tick, ms_per_tick } => (tick * ms_per_tick) as f64 / 1000.0,
            TimeSource::Wall { started } => started.elapsed().as_secs_f64(),
        }
    }
}

/// One simulated electronic control unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualEcu {
    /// The identifier this ECU answers on, e.g. `0x7E8`.
    pub response_id: u16,
    /// Developer-facing label. Modules other than the engine controller are
    /// named by address because their function is vehicle-specific and
    /// unverified.
    pub label: String,
    /// Whether the module implements ReadDataByIdentifier at all. One that
    /// does refuses an identifier it does not hold with requestOutOfRange;
    /// one that does not refuses the service. Measured on a 2023 Honda
    /// Odyssey (2026-10-04): all thirteen modules answered `7F 22 31` to
    /// every standard identification identifier.
    pub reads_identifiers: bool,
    /// Service 09 PID 0A "ECU name", exactly 20 ASCII characters.
    pub ecu_name: Option<String>,
    /// Service 09 PID 04 calibration identifiers, 16 ASCII characters each.
    pub calibration_ids: Vec<String>,
    /// Service 09 PID 06 calibration verification numbers.
    pub cvns: Vec<u32>,
    /// Service 01 PIDs this ECU implements.
    pub supported_service01: Vec<u8>,
    /// Service 09 info types this ECU implements.
    pub supported_service09: Vec<u8>,
    /// Whether this ECU reports diagnostic trouble codes.
    pub reports_dtcs: bool,
    /// Whether this ECU runs service 06 on-board monitors. Only the engine
    /// controller does, which is also how a real vehicle behaves.
    pub runs_monitors: bool,
    /// Whether this ECU answers the VIN request.
    pub reports_vin: bool,
    /// Fault records this module returns to UDS `0x19 0x02`, as raw 4-byte
    /// entries.
    ///
    /// `None` means the module does not implement the service at all, which is
    /// a genuinely different answer from an empty list — "I have no fault
    /// memory" versus "my fault memory is empty" — and both occur on real
    /// vehicles, so both are modelled.
    pub uds_faults: Option<Vec<[u8; 4]>>,
    /// Configuration records this module serves to UDS `0x22` and accepts on
    /// `0x2E`, keyed by data identifier.
    ///
    /// Deliberately raw bytes with no interpretation. The simulator has no idea
    /// which bit means "fold the mirrors" and must not: that mapping lives in a
    /// vehicle profile, and if the simulator knew it too there would be two
    /// copies of the one fact this project is careful about, which is exactly
    /// how a test comes to pass against a mapping that is wrong.
    ///
    /// An empty map means the module answers `0x22` with serviceNotSupported,
    /// which is what most modules on most vehicles actually do.
    pub config_records: BTreeMap<u16, Vec<u8>>,
    /// How this module behaves when asked to change one of those records.
    pub config_write: ConfigWriteBehaviour,
    /// How it answers a freeze frame request with no frame stored. SAE J1979
    /// allows both silence and a causing code of `0000`, and real modules do
    /// each, so the core has to take either as "nothing stored".
    pub no_frame_as_zero_code: bool,
}

/// What a module does with a configuration write.
///
/// Real modules do all three of these, and the third is the one that matters:
/// a module that answers "accepted" and then does not change is exactly why a
/// positive response is not allowed to count as a successful change. An app
/// tested only against a simulator that always tells the truth would report
/// that write as a success.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfigWriteBehaviour {
    /// Accepts the write and applies it.
    #[default]
    Accept,
    /// Refuses with conditionsNotCorrect, the way a module outside the session
    /// it wants, or with a security access it has not been given, does.
    Refuse,
    /// Answers positively and changes nothing.
    AcceptButIgnore,
}

impl VirtualEcu {
    /// The request identifier that physically addresses this ECU.
    pub fn request_id(&self) -> u16 {
        self.response_id.saturating_sub(8)
    }

    fn supports_01(&self, pid: u8) -> bool {
        is_mask_pid(pid) || self.supported_service01.contains(&pid)
    }
}

/// True for the service 01 PIDs that carry a supported-PID bitmask.
fn is_mask_pid(pid: u8) -> bool {
    matches!(pid, 0x00 | 0x20 | 0x40 | 0x60 | 0x80 | 0xA0 | 0xC0)
}

/// One ECU's answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcuReply {
    /// Identifier the reply is sent from: `0x7E8`, or `0x18DAF110` on a
    /// vehicle with 29-bit addressing.
    pub response_id: u32,
    /// Full response PDU, service byte first.
    pub payload: Vec<u8>,
}

/// The simulated vehicle.
#[derive(Debug, Clone)]
pub struct VirtualVehicle {
    /// Vehicle identification number this vehicle reports.
    pub vin: String,
    /// The active fault scenario.
    pub scenario: Scenario,
    /// The modules on the primary bus.
    pub ecus: Vec<VirtualEcu>,
    /// Modules on the second bus, pins 3 and 11, answering only there.
    pub secondary_ecus: Vec<VirtualEcu>,
    /// Simulated clock.
    pub time: TimeSource,
    /// Set by a service 04 request. The safety gate is supposed to make this
    /// unreachable; the flag exists so a test can prove it stayed false.
    pub dtcs_cleared: bool,
    /// Key on, engine not running.
    ///
    /// # Why this state had to exist
    ///
    /// It is the state every configuration change on a real vehicle is made
    /// in — the safety gate requires the engine off before it will write a
    /// setting — and the simulator could not be put into it. Every scenario
    /// idles. So the write tests ran against a vehicle whose engine was
    /// running and passed anyway, because nothing in the configuration flow
    /// read engine speed and the precondition was evaluated against a field
    /// nobody had ever filled in.
    ///
    /// That is not a simulator gap on its own; it is the simulator being
    /// unable to model the situation that would have exposed the real bug.
    /// Measured on a 2019 F-250 on 2026-09-13: the write was refused with
    /// "vehicle speed has not been read" while the preview had already
    /// reported every check green.
    ///
    /// Engine speed reads zero and run time reads zero. Everything else the
    /// scenario says is left alone: a module still answers, faults are still
    /// stored, voltage is still whatever the scenario models.
    pub engine_stopped: bool,
    /// 29-bit addressing (ISO 15765-4 protocol 7), as a 2023 Honda Odyssey
    /// uses. On such a vehicle each module's `response_id` is its one-byte
    /// address: it is asked at `18DA{addr}F1` and answers from `18DAF1{addr}`.
    pub extended: bool,
    /// ISO 9141-2 on the K-line (protocol 3), as most pre-2008 Asian and
    /// European vehicles use. There is no CAN and no UDS: modules answer only
    /// the legislated services, only to the functional header `686AF1`, from
    /// a one-byte source address (`10` for the engine), in frames the adapter
    /// prints with a header and a checksum.
    pub k_line: bool,
    /// What the engine burns, as PID 0x51 encodes it.
    pub fuel_type: u8,
}

impl VirtualVehicle {
    /// The development vehicle: an engine controller plus two other modules
    /// answering at standard OBD-II addresses.
    pub fn f250_2019(scenario: ScenarioId) -> VirtualVehicle {
        let engine = VirtualEcu {
            response_id: 0x7E8,
            label: String::from("Engine control module"),
            ecu_name: Some(pad_ascii("SIM ENGINE CONTROL", 20)),
            calibration_ids: vec![pad_ascii("SIMULATED-CAL-01", 16)],
            cvns: vec![0x1A2B_3C4D],
            // 0x20/0x40/0x60 are the "more PIDs follow" markers. A real ECU
            // reports each one inside the preceding mask so a tool can walk
            // the chain, and so does this one.
            supported_service01: vec![
                0x01, 0x03, 0x04, 0x05, 0x0B, 0x0C, 0x0D, 0x0F, 0x10, 0x11, 0x1C, 0x1F, 0x20, 0x21,
                0x23, 0x2C, 0x2D, 0x2F, 0x30, 0x31, 0x33, 0x40, 0x42, 0x43, 0x45, 0x46, 0x49, 0x4A,
                0x51, 0x5A, 0x5C, 0x5E, 0x60, 0x61, 0x62, 0x63, 0x78, 0x7C,
            ],
            supported_service09: vec![0x02, 0x04, 0x06, 0x0A],
            reports_dtcs: true,
            runs_monitors: true,
            reports_vin: true,
            uds_faults: Some(Vec::new()),
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Accept,
            reads_identifiers: false,
            no_frame_as_zero_code: false,
        };
        // Two further modules answer the standard broadcast. Their function is
        // not asserted: on a given vehicle 7EA and 7EB could be almost
        // anything, and guessing would be exactly the kind of invention the
        // handoff forbids.
        let second = VirtualEcu {
            response_id: 0x7EA,
            label: String::from("OBD module at 7EA"),
            ecu_name: Some(pad_ascii("SIM MODULE 7EA", 20)),
            calibration_ids: vec![pad_ascii("SIMULATED-CAL-02", 16)],
            cvns: vec![0x5566_7788],
            supported_service01: vec![0x01, 0x05, 0x0C, 0x0D, 0x1C, 0x20, 0x40, 0x42],
            supported_service09: vec![0x0A],
            reports_dtcs: true,
            runs_monitors: false,
            reports_vin: false,
            uds_faults: Some(Vec::new()),
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Accept,
            reads_identifiers: false,
            no_frame_as_zero_code: false,
        };
        let third = VirtualEcu {
            response_id: 0x7EB,
            label: String::from("OBD module at 7EB"),
            ecu_name: Some(pad_ascii("SIM MODULE 7EB", 20)),
            calibration_ids: Vec::new(),
            cvns: Vec::new(),
            supported_service01: vec![0x01, 0x0C, 0x1C, 0x20, 0x40, 0x42],
            supported_service09: vec![0x0A],
            reports_dtcs: false,
            runs_monitors: false,
            reports_vin: false,
            uds_faults: None,
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Accept,
            reads_identifiers: false,
            no_frame_as_zero_code: false,
        };

        // Two modules outside the legislated emissions block, answering UDS and
        // nothing else.
        //
        // This is the case the product existed without for months: a vehicle
        // whose engine controller is spotlessly clean while something else on
        // the same wires has faults nobody was asking about. Service 03 cannot
        // see these modules at all — they are not emissions controllers, they
        // do not answer the 0x7DF broadcast, and no amount of reading trouble
        // codes the legislated way will ever mention them.
        //
        // Their addresses and their codes are invented, and are meant to be:
        // the point is to exercise the discovery sweep, not to claim that any
        // particular vehicle puts a brake controller at 0x760.
        let brakes = VirtualEcu {
            response_id: 0x768,
            label: String::from("OBD module at 768"),
            ecu_name: None,
            calibration_ids: Vec::new(),
            cvns: Vec::new(),
            // Answers no service 01 PIDs at all: invisible to a code reader.
            supported_service01: Vec::new(),
            supported_service09: Vec::new(),
            reports_dtcs: false,
            runs_monitors: false,
            reports_vin: false,
            uds_faults: Some(vec![
                // C0035-00, wheel speed sensor circuit. Confirmed and failing.
                // 0x40 not 0xC0: the top two bits select the system letter, and
                // 0xC0 is a U-code. Getting this wrong in the fixture is how a
                // decoder bug and a fixture bug look identical.
                [0x40, 0x35, 0x00, 0x09],
                // U0121-87, lost communication with the ABS module. Stored,
                // not currently failing — the common and confusing case.
                [0xC1, 0x21, 0x87, 0x08],
                // B1C09-00 with status 0x50: test not completed this cycle or
                // since the last clear. Not a fault. Measured on a 2019 F-250:
                // every one of ~480 records a full scan returned looked like
                // this, and the app was calling each of them pending.
                [0x9C, 0x09, 0x00, 0x50],
            ]),
            // The odometer, where OBDb's Ford-F-250 set says a brake module
            // keeps it, with the distance read on the real truck (2026-09-28).
            config_records: BTreeMap::from([(0xDD01u16, vec![0x02, 0x67, 0x21])]),
            config_write: ConfigWriteBehaviour::Accept,
            reads_identifiers: false,
            no_frame_as_zero_code: false,
        };
        let body = VirtualEcu {
            response_id: 0x7A8,
            label: String::from("OBD module at 7A8"),
            ecu_name: None,
            calibration_ids: Vec::new(),
            cvns: Vec::new(),
            supported_service01: Vec::new(),
            supported_service09: Vec::new(),
            reports_dtcs: false,
            runs_monitors: false,
            reports_vin: false,
            // Present, healthy, and worth reporting as such: "we asked and it
            // said nothing is wrong" is a finding.
            uds_faults: Some(Vec::new()),
            // A body module that holds configuration, which is what makes the
            // whole read → change → read-back path exercisable with no vehicle.
            //
            // These bytes mean nothing here on purpose. The simulator does not
            // know which bit is which feature and must not: that fact lives in
            // a vehicle profile, and keeping the only copy there is what stops
            // a test passing against a mapping that is wrong. A profile pointed
            // at identifier 0xDE01 will find byte 3 sitting at 0b1011_0011.
            config_records: BTreeMap::from([
                (0xDE01u16, vec![0x00, 0x11, 0x22, 0b1011_0011, 0x44, 0x55]),
                (0xDE02u16, vec![0x01, 0x00]),
                // The standard identification identifiers, padded the way real
                // modules pad them. A full scan reads these to name the module.
                (0xF197u16, b"BODY CONTROL MODULE  \xFF\xFF".to_vec()),
                (0xF187u16, b"SIM-BCM-14B476".to_vec()),
                (0xF18Au16, b"SIMSUPPLY".to_vec()),
                (0xF191u16, b"SIM-HW-01\x00".to_vec()),
                (0xF195u16, b"1.2.3".to_vec()),
            ]),
            config_write: ConfigWriteBehaviour::Accept,
            reads_identifiers: false,
            no_frame_as_zero_code: false,
        };

        VirtualVehicle {
            vin: String::from(SIMULATED_VIN),
            scenario: Scenario::new(scenario),
            ecus: vec![engine, second, third, brakes, body],
            secondary_ecus: vec![
                // Module at 72E - Door module
                VirtualEcu {
                    response_id: 0x72E,
                    label: String::from("Module at 72E"),
                    ecu_name: Some(pad_ascii("SIM DOOR MODULE", 20)),
                    calibration_ids: Vec::new(),
                    cvns: Vec::new(),
                    supported_service01: Vec::new(),
                    supported_service09: Vec::new(),
                    reports_dtcs: false,
                    runs_monitors: false,
                    reports_vin: false,
                    uds_faults: None,
                    // Like every Ford module measured on a 2019 F-250: no
                    // standard name (F197 is refused), Ford part numbers under
                    // F113 and F188, NUL-padded to 24 bytes.
                    config_records: BTreeMap::from([
                        (0xF113u16, pad_nul(b"JC3T-14B531-AA", 24)),
                        (0xF188u16, pad_nul(b"JC3T-14C064-AA", 24)),
                        // Tire pressures as the real truck's 72E gave them,
                        // in twentieths of a psi: 52.8, 54.1, 60.3, 60.6.
                        (0x2813u16, vec![0x04, 0x20]),
                        (0x2814u16, vec![0x04, 0x3A]),
                        (0x2815u16, vec![0x04, 0xB6]),
                        (0x2816u16, vec![0x04, 0xBC]),
                    ]),
                    config_write: ConfigWriteBehaviour::Accept,
                    reads_identifiers: false,
                    no_frame_as_zero_code: false,
                },
                // Module at 74E - Seat module
                VirtualEcu {
                    response_id: 0x74E,
                    label: String::from("Module at 74E"),
                    ecu_name: Some(pad_ascii("SIM SEAT MODULE", 20)),
                    calibration_ids: Vec::new(),
                    cvns: Vec::new(),
                    supported_service01: Vec::new(),
                    supported_service09: Vec::new(),
                    reports_dtcs: false,
                    runs_monitors: false,
                    reports_vin: false,
                    uds_faults: None,
                    // A part number whose base this build does not know.
                    config_records: BTreeMap::from([(0xF113u16, pad_nul(b"FL3T-19G468-AA", 24))]),
                    config_write: ConfigWriteBehaviour::Accept,
                    reads_identifiers: false,
                    no_frame_as_zero_code: false,
                },
            ],
            time: TimeSource::deterministic(),
            dtcs_cleared: false,
            // Running, like every scenario. A test that needs the key-on,
            // engine-off state asks for it.
            engine_stopped: false,
            extended: false,
            k_line: false,
            fuel_type: 0x04,
        }
    }

    /// A petrol vehicle on 29-bit CAN, shaped after the owner's 2023 Honda
    /// Odyssey: the engine controller at `18DAF110` and the transmission at
    /// `18DAF11E`, the two addresses measured on the real one. No second bus.
    ///
    /// It exists so the core meets a vehicle that is not a Ford in every way
    /// the Ford was convenient: another make, another addressing scheme, and
    /// an engine with fuel trims.
    pub fn honda_odyssey(scenario: ScenarioId) -> VirtualVehicle {
        let engine = VirtualEcu {
            response_id: 0x10,
            label: String::from("Engine control module"),
            ecu_name: Some(pad_ascii("ECM-EngineControl", 20)),
            // The identification and verification number a 2023 Odyssey's
            // engine controller reported on 2026-10-04.
            calibration_ids: vec![pad_ascii("37805-5MR-C120", 16)],
            cvns: vec![0x16B6_A354],
            // No 05, 0F or 10, as on the real one: coolant temperature,
            // intake air temperature and air flow are on 67, 68 and 66 alone.
            // With the older three listed here, nothing noticed that a
            // procedure waiting on a warm engine could never see one.
            supported_service01: vec![
                0x01, 0x03, 0x04, 0x06, 0x07, 0x0B, 0x0C, 0x0D, 0x11, 0x1C, 0x1F, 0x20, 0x21, 0x2F,
                0x30, 0x31, 0x33, 0x40, 0x42, 0x45, 0x46, 0x49, 0x51, 0x60, 0x66, 0x67, 0x68,
            ],
            supported_service09: vec![0x02, 0x04, 0x06, 0x0A],
            reports_dtcs: true,
            // The scenarios' monitor results are a diesel's. A petrol engine
            // reporting a NOx adsorber would be the simulator inventing.
            runs_monitors: false,
            reports_vin: true,
            uds_faults: Some(Vec::new()),
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Refuse,
            reads_identifiers: true,
            // The Ford's engine stays silent; this one answers the other way
            // J1979 allows, so both are exercised.
            no_frame_as_zero_code: true,
        };
        let transmission = VirtualEcu {
            response_id: 0x1E,
            label: String::from("Transmission control module"),
            ecu_name: Some(pad_ascii("TCM-TransmisCtrl", 20)),
            // As its transmission controller reported them the same day.
            calibration_ids: vec![pad_ascii("28102-5MX-A200", 16)],
            cvns: vec![0x550C_681C],
            supported_service01: vec![0x01, 0x0D],
            supported_service09: vec![0x04, 0x06, 0x0A],
            reports_dtcs: true,
            runs_monitors: false,
            reports_vin: false,
            uds_faults: Some(Vec::new()),
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Refuse,
            reads_identifiers: true,
            no_frame_as_zero_code: false,
        };
        VirtualVehicle {
            vin: String::from(SIMULATED_HONDA_VIN),
            scenario: Scenario::new(scenario),
            ecus: vec![engine, transmission],
            secondary_ecus: Vec::new(),
            time: TimeSource::deterministic(),
            dtcs_cleared: false,
            engine_stopped: false,
            extended: true,
            k_line: false,
            fuel_type: 0x01,
        }
    }

    /// A 2004 Toyota on ISO 9141-2: no CAN, no UDS, no PID 0x51.
    ///
    /// Shaped after what a vehicle of that age offers: an engine module at
    /// source address `10` answering the legislated services, and an automatic
    /// transmission module at `18` that reports little beyond its codes.
    pub fn toyota_2004(scenario: ScenarioId) -> VirtualVehicle {
        let engine = VirtualEcu {
            response_id: 0x10,
            label: String::from("Engine control module"),
            ecu_name: None,
            calibration_ids: vec![pad_ascii("34715100", 16)],
            cvns: Vec::new(),
            supported_service01: vec![
                0x01, 0x03, 0x04, 0x05, 0x06, 0x07, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x13, 0x14,
                0x15, 0x1C, 0x20, 0x21,
            ],
            supported_service09: vec![0x02, 0x04],
            reports_dtcs: true,
            runs_monitors: false,
            reports_vin: true,
            uds_faults: None,
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Refuse,
            reads_identifiers: false,
            no_frame_as_zero_code: true,
        };
        let transmission = VirtualEcu {
            response_id: 0x18,
            label: String::from("Transmission control module"),
            ecu_name: None,
            calibration_ids: Vec::new(),
            cvns: Vec::new(),
            supported_service01: vec![0x01],
            supported_service09: Vec::new(),
            reports_dtcs: true,
            runs_monitors: false,
            reports_vin: false,
            uds_faults: None,
            config_records: BTreeMap::new(),
            config_write: ConfigWriteBehaviour::Refuse,
            reads_identifiers: false,
            no_frame_as_zero_code: false,
        };
        VirtualVehicle {
            vin: String::from(SIMULATED_TOYOTA_VIN),
            scenario: Scenario::new(scenario),
            ecus: vec![engine, transmission],
            secondary_ecus: Vec::new(),
            time: TimeSource::deterministic(),
            dtcs_cleared: false,
            engine_stopped: false,
            extended: false,
            k_line: true,
            fuel_type: 0x01,
        }
    }

    /// Whether `target_id` addresses `ecu` on this vehicle.
    fn addresses(&self, target_id: u32, ecu: &VirtualEcu) -> bool {
        if self.k_line {
            // Only the functional header: a scan tool on the K-line does not
            // address one module, and the modules answer as one. Three bytes:
            // a priority set for 29-bit CAN means nothing on the K-line.
            return target_id & 0x00FF_FFFF == 0x0068_6AF1;
        }
        if self.extended {
            // Functional `18DB33F1`, or physical `18DA{addr}F1`.
            target_id == 0x18DB_33F1
                || target_id == 0x18DA_00F1 | (u32::from(ecu.response_id as u8) << 8)
        } else {
            target_id == 0x7DF || target_id == u32::from(ecu.request_id())
        }
    }

    /// The identifier `ecu` answers from on this vehicle.
    fn reply_id(&self, ecu: &VirtualEcu) -> u32 {
        if self.k_line {
            return u32::from(ecu.response_id as u8);
        }
        if self.extended {
            0x18DA_F100 | u32::from(ecu.response_id as u8)
        } else {
            u32::from(ecu.response_id)
        }
    }

    /// Use the wall clock instead of the deterministic tick clock.
    pub fn with_wall_clock(mut self) -> Self {
        self.time = TimeSource::wall();
        self
    }

    /// Simulated seconds since the engine started.
    pub fn elapsed_s(&self) -> f64 {
        self.time.seconds()
    }

    /// The vehicle's current physical state.
    pub fn state(&self) -> VehicleState {
        let mut s = self.scenario.state_at(self.elapsed_s());
        if self.engine_stopped {
            s.rpm = 0.0;
            s.run_time_s = 0.0;
            // A stopped engine is a stopped vehicle. Leaving the scenario's
            // speed in place would model a truck coasting with the engine off,
            // which is not the state anybody is trying to reach here.
            s.speed_kph = 0.0;
        }
        s.fuel_type = self.fuel_type;
        if self.fuel_type != 0x04 {
            // A petrol engine at operating temperature trims around zero.
            let t = self.elapsed_s();
            s.short_fuel_trim_pct = 2.3 * crate::state::wobble(t, 0.7, 1.9);
            s.long_fuel_trim_pct = 3.1;
            // The sensor before the converter switches rich and lean in
            // closed loop; the one after sits steady behind a working one.
            s.o2_upstream_v = 0.45 + 0.4 * crate::state::wobble(t, 1.3, 2.9);
            s.o2_downstream_v = 0.65;
        }
        s
    }

    /// Serve one request PDU addressed to `target_id`.
    ///
    /// `target_id` is `0x7DF` for a broadcast, or a physical request id. The
    /// returned vector is empty when nothing answers, which the adapter layer
    /// turns into `NO DATA`.
    pub fn handle(&mut self, target_id: u32, request: &[u8]) -> Vec<EcuReply> {
        self.handle_on_bus(false, target_id, request)
    }

    /// Serve one request PDU addressed to `target_id` on the second bus.
    ///
    /// Used when the adapter has selected pins 3 and 11. The modules there are
    /// a separate set: nothing on the primary bus answers, and nothing here
    /// answers while the primary bus is selected.
    pub fn handle_secondary(&mut self, target_id: u32, request: &[u8]) -> Vec<EcuReply> {
        self.handle_on_bus(true, target_id, request)
    }

    /// One bus's modules answering one request.
    ///
    /// The list is moved out of `self` for the duration, so answering can take
    /// `&self` while a write still lands on the real module.
    fn handle_on_bus(&mut self, secondary: bool, target_id: u32, request: &[u8]) -> Vec<EcuReply> {
        let mut ecus =
            std::mem::take(if secondary { &mut self.secondary_ecus } else { &mut self.ecus });
        let replies = self.answer_from(&mut ecus, target_id, request);
        *(if secondary { &mut self.secondary_ecus } else { &mut self.ecus }) = ecus;
        replies
    }

    fn answer_from(
        &mut self,
        ecus: &mut [VirtualEcu],
        target_id: u32,
        request: &[u8],
    ) -> Vec<EcuReply> {
        self.time.advance();
        if !self.scenario.vehicle_answers || request.is_empty() {
            return Vec::new();
        }
        let state = self.state();

        // Snapshot what each ECU needs before the borrow, so answering can
        // take &self.
        let addressed: Vec<usize> = ecus
            .iter()
            .enumerate()
            .filter(|(_, e)| self.addresses(target_id, e))
            .map(|(i, _)| i)
            .collect();

        let mut replies = Vec::new();
        for i in addressed {
            if let Some(payload) = self.answer(&ecus[i], request, &state) {
                // A configuration write that the module accepted actually
                // changes it. Applied here because `answer` takes `&self` on
                // purpose - one place mutates a module, and it is this one.
                // AcceptButIgnore answers positively and changes nothing, which
                // is why the app is not allowed to treat a positive response as
                // a changed setting.
                if request[0] == 0x2E
                    && payload.first() == Some(&0x6E)
                    && request.len() >= 3
                    && ecus[i].config_write == ConfigWriteBehaviour::Accept
                {
                    let did = u16::from_be_bytes([request[1], request[2]]);
                    ecus[i].config_records.insert(did, request[3..].to_vec());
                }
                // A UDS clear empties that module's fault memory, and only
                // that module's: the emissions codes service 04 clears are a
                // different store.
                if request[0] == 0x14 && payload.first() == Some(&0x54) {
                    ecus[i].uds_faults = Some(Vec::new());
                }
                replies.push(EcuReply { response_id: self.reply_id(&ecus[i]), payload });
            }
        }

        // Service 04 is the one request that changes vehicle state. It is
        // implemented so that the safety gate is what prevents it, not a
        // missing feature.
        if request[0] == Service::ClearDtcs.id() && !replies.is_empty() {
            self.dtcs_cleared = true;
        }
        replies
    }

    fn answer(&self, ecu: &VirtualEcu, request: &[u8], state: &VehicleState) -> Option<Vec<u8>> {
        let service = request[0];
        match Service::from_id(service) {
            Some(Service::CurrentData) => {
                let pid = *request.get(1)?;
                if !ecu.supports_01(pid) {
                    return None;
                }
                if is_mask_pid(pid) {
                    // Only answer a mask that actually has bits set: a real ECU
                    // does not answer 0x60 when it supports nothing above 0x60.
                    let mask = encode_supported_pids(pid, &ecu.supported_service01);
                    let next_mask_supported =
                        ecu.supported_service01.iter().any(|p| *p > pid && *p <= pid + 32);
                    if !next_mask_supported {
                        return None;
                    }
                    let mut v = vec![0x41, pid];
                    v.extend_from_slice(&mask);
                    return Some(v);
                }
                let data = encode_pid(pid, state)?;
                let mut v = vec![0x41, pid];
                v.extend_from_slice(&data);
                Some(v)
            }
            Some(Service::FreezeFrame) => {
                let pid = *request.get(1)?;
                let frame = *request.get(2).unwrap_or(&0);
                if !ecu.reports_dtcs || frame != 0 {
                    return None;
                }
                let Some(ff) = self.scenario.freeze_frame.as_ref() else {
                    return (ecu.no_frame_as_zero_code && pid == 0x02)
                        .then(|| vec![0x42, 0x02, frame, 0x00, 0x00]);
                };
                let mut v = vec![0x42, pid, frame];
                if pid == 0x02 {
                    // PID 02 of a freeze frame is the DTC that caused it.
                    let code = self
                        .scenario
                        .dtcs_with_status(DtcStatus::Confirmed)
                        .first()
                        .map(|d| d.code.clone())?;
                    let bytes = aim_protocols::encode_dtc(&code).ok()?;
                    v.extend_from_slice(&bytes);
                } else {
                    if !ecu.supports_01(pid) {
                        return None;
                    }
                    v.extend_from_slice(&encode_pid(pid, ff)?);
                }
                Some(v)
            }
            Some(Service::MonitorResults) => {
                let mid = *request.get(1)?;
                if !ecu.runs_monitors || self.scenario.monitor_tests.is_empty() {
                    return None;
                }
                if is_mask_pid(mid) {
                    let supported = self.supported_mids();
                    // As with service 01, a mask with nothing above it is not
                    // answered at all rather than answered with zeroes.
                    if !supported.iter().any(|m| *m > mid && *m <= mid.saturating_add(32)) {
                        return None;
                    }
                    let mask = encode_supported_pids(mid, &supported);
                    let mut v = vec![0x46, mid];
                    v.extend_from_slice(&mask);
                    return Some(v);
                }
                // Every test for this monitor comes back in one response, and
                // each record restates the monitor id — including the first,
                // whose id doubles as the response's echoed byte.
                let tests: Vec<_> =
                    self.scenario.monitor_tests.iter().filter(|t| t.mid == mid).collect();
                if tests.is_empty() {
                    return None;
                }
                let mut v = vec![0x46];
                for t in tests {
                    v.extend_from_slice(&[t.mid, t.tid, t.uasid]);
                    v.extend_from_slice(&t.value.to_be_bytes());
                    v.extend_from_slice(&t.min.to_be_bytes());
                    v.extend_from_slice(&t.max.to_be_bytes());
                }
                Some(v)
            }
            Some(Service::StoredDtcs) => self.dtc_response(ecu, 0x43, DtcStatus::Confirmed),
            Some(Service::PendingDtcs) => self.dtc_response(ecu, 0x47, DtcStatus::Pending),
            Some(Service::PermanentDtcs) => self.dtc_response(ecu, 0x4A, DtcStatus::Permanent),
            Some(Service::ClearDtcs) => {
                if ecu.reports_dtcs {
                    Some(vec![0x44])
                } else {
                    None
                }
            }
            Some(Service::VehicleInfo) => {
                let info = *request.get(1)?;
                if info != 0x00 && !ecu.supported_service09.contains(&info) {
                    return None;
                }
                match info {
                    0x00 => {
                        let mask = encode_supported_pids(0x00, &ecu.supported_service09);
                        let mut v = vec![0x49, 0x00];
                        v.extend_from_slice(&mask);
                        Some(v)
                    }
                    0x02 if ecu.reports_vin => {
                        let mut v = vec![0x49, 0x02, 0x01];
                        v.extend_from_slice(self.vin.as_bytes());
                        Some(v)
                    }
                    0x04 if !ecu.calibration_ids.is_empty() => {
                        let mut v = vec![0x49, 0x04, ecu.calibration_ids.len() as u8];
                        for c in &ecu.calibration_ids {
                            v.extend_from_slice(c.as_bytes());
                        }
                        Some(v)
                    }
                    0x06 if !ecu.cvns.is_empty() => {
                        let mut v = vec![0x49, 0x06, ecu.cvns.len() as u8];
                        for c in &ecu.cvns {
                            v.extend_from_slice(&c.to_be_bytes());
                        }
                        Some(v)
                    }
                    0x0A => {
                        let name = ecu.ecu_name.as_ref()?;
                        let mut v = vec![0x49, 0x0A, 0x01];
                        v.extend_from_slice(name.as_bytes());
                        Some(v)
                    }
                    _ => None,
                }
            }
            // An unimplemented service gets a proper negative response from a
            // module that is listening, so the negative-response path is
            // exercised rather than being indistinguishable from silence.
            // UDS. Handled after the OBD-II services so a J1979 request is
            // never mistaken for one, and deliberately answered by every
            // module rather than only the emissions pair - modelling the whole
            // point of a UDS scan, which is that the body and chassis
            // controllers are there and nobody was asking them.
            None if service == 0x3E => {
                // TesterPresent: inert, and the discovery probe.
                Some(vec![0x7E, 0x00])
            }
            None if service == 0x19 && ecu.uds_faults.is_some() => {
                let faults = ecu.uds_faults.as_ref().expect("checked");
                let mut v = vec![0x59, 0x02, 0xFF];
                for f in faults.iter() {
                    v.extend_from_slice(f);
                }
                Some(v)
            }
            None if service == 0x19 => {
                // A module with no fault memory service. Common, and a
                // different answer from "no faults".
                Some(vec![0x7F, 0x19, 0x11])
            }
            // ClearDiagnosticInformation. Three bytes of group; anything else
            // is malformed. Cleared in `handle`, the one place that mutates.
            None if service == 0x14 && ecu.uds_faults.is_some() => {
                if request.len() == 4 {
                    Some(vec![0x54])
                } else {
                    Some(vec![0x7F, 0x14, 0x13])
                }
            }
            None if service == 0x14 => Some(vec![0x7F, 0x14, 0x11]),
            // ReadDataByIdentifier. A module that has been given no
            // configuration records answers serviceNotSupported, which is what
            // most modules on most vehicles do.
            None if service == 0x22 => {
                let did = match request.get(1..3) {
                    Some([hi, lo]) => u16::from_be_bytes([*hi, *lo]),
                    // Malformed: a DID is two bytes and this was not.
                    _ => return Some(vec![0x7F, 0x22, 0x13]),
                };
                match ecu.config_records.get(&did) {
                    Some(record) => {
                        let mut v = vec![0x62, (did >> 8) as u8, did as u8];
                        v.extend_from_slice(record);
                        Some(v)
                    }
                    None if ecu.config_records.is_empty() && !ecu.reads_identifiers => {
                        Some(vec![0x7F, 0x22, 0x11])
                    }
                    // The module does configuration, but not this identifier.
                    None => Some(vec![0x7F, 0x22, 0x31]),
                }
            }
            // WriteDataByIdentifier. Deliberately strict about length: a real
            // module rejects a record of the wrong size rather than accepting a
            // truncated one, and an app that only ever meets a lenient
            // simulator will not have handled the rejection.
            None if service == 0x2E => {
                let did = match request.get(1..3) {
                    Some([hi, lo]) => u16::from_be_bytes([*hi, *lo]),
                    _ => return Some(vec![0x7F, 0x2E, 0x13]),
                };
                let value = &request[3.min(request.len())..];
                // conditionsNotCorrect: the module is there, understands the
                // request, and will not do it. A module outside the session it
                // wants, or without a security access it has been given, says
                // exactly this.
                if ecu.config_write == ConfigWriteBehaviour::Refuse {
                    return Some(vec![0x7F, 0x2E, 0x22]);
                }
                match ecu.config_records.get(&did) {
                    None if ecu.config_records.is_empty() => Some(vec![0x7F, 0x2E, 0x11]),
                    None => Some(vec![0x7F, 0x2E, 0x31]),
                    Some(existing) if existing.len() != value.len() => {
                        // incorrectMessageLengthOrInvalidFormat
                        Some(vec![0x7F, 0x2E, 0x13])
                    }
                    // Accepted. The record itself is updated in `handle`,
                    // which is the one place that may mutate a module - the
                    // same arrangement service 04 uses.
                    Some(_) => Some(vec![0x6E, (did >> 8) as u8, did as u8]),
                }
            }
            None if ecu.reports_dtcs => Some(vec![0x7F, service, 0x11]),
            None => None,
        }
    }

    /// The monitor ids the engine controller advertises in its service 06
    /// masks: the monitors it actually has, plus the mask boundaries needed to
    /// reach them.
    ///
    /// A real ECU reports each continuation boundary inside the preceding mask
    /// so a tool can walk the chain — the same convention this simulator already
    /// follows for service 01 — and a monitor high in the range is unreachable
    /// without them.
    fn supported_mids(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.scenario.monitor_tests.iter().map(|t| t.mid).collect();
        let highest = v.iter().copied().max().unwrap_or(0);
        v.extend((1..=6).map(|n| n * 0x20).filter(|b| *b < highest));
        v.sort_unstable();
        v.dedup();
        v
    }

    fn dtc_response(&self, ecu: &VirtualEcu, response: u8, status: DtcStatus) -> Option<Vec<u8>> {
        if !ecu.reports_dtcs {
            return None;
        }
        let codes: Vec<&crate::scenario::SimDtc> =
            if self.dtcs_cleared { Vec::new() } else { self.scenario.dtcs_with_status(status) };
        // ISO 15765-4 puts a code count between the service byte and the
        // codes; the pre-CAN protocols do not. This vehicle speaks CAN.
        let mut v = vec![response, codes.len() as u8];
        for d in codes {
            match aim_protocols::encode_dtc(&d.code) {
                Ok(bytes) => v.extend_from_slice(&bytes),
                Err(_) => return None,
            }
        }
        Some(v)
    }
}

/// Right-pad (or truncate) to exactly `n` ASCII characters, as service 09
/// fixed-width records require.
fn pad_ascii(s: &str, n: usize) -> String {
    let mut out: String = s.chars().take(n).collect();
    while out.len() < n {
        out.push(' ');
    }
    out
}

/// Pad an identification record with NULs to a fixed width, as Ford modules do.
fn pad_nul(text: &[u8], width: usize) -> Vec<u8> {
    let mut v = text.to_vec();
    v.resize(width.max(text.len()), 0x00);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_protocols::{decode_dtc_list, decode_supported_pids, decode_vin};

    fn vehicle(id: ScenarioId) -> VirtualVehicle {
        VirtualVehicle::f250_2019(id)
    }

    #[test]
    fn the_simulated_vin_has_a_valid_check_digit() {
        // The VIN decoder is real, so the VIN it is fed must be too.
        let info = aim_decoders::decode_vin_info(SIMULATED_VIN, 2026).unwrap();
        assert!(info.check_digit_valid, "simulated VIN check digit is wrong");
        assert_eq!(info.wmi, "1FT");
    }

    #[test]
    fn a_broadcast_is_answered_by_every_module_that_implements_the_pid() {
        let mut v = vehicle(ScenarioId::Healthy);
        // PID 0C (engine rpm) is implemented by all three.
        let replies = v.handle(0x7DF, &[0x01, 0x0C]);
        assert_eq!(replies.len(), 3);
        // PID 5C (oil temperature) only by the engine controller.
        let replies = v.handle(0x7DF, &[0x01, 0x5C]);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].response_id, 0x7E8);
    }

    #[test]
    fn a_physical_request_is_answered_by_exactly_one_module() {
        let mut v = vehicle(ScenarioId::Healthy);
        let replies = v.handle(0x7E2, &[0x01, 0x0C]);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].response_id, 0x7EA);
    }

    #[test]
    fn nobody_answers_an_unimplemented_pid() {
        let mut v = vehicle(ScenarioId::Healthy);
        assert!(v.handle(0x7DF, &[0x01, 0xFE]).is_empty());
    }

    #[test]
    fn the_supported_pid_mask_agrees_with_what_the_vehicle_actually_answers() {
        // This is the invariant that keeps the simulator honest: a scan tool
        // that trusts the mask must never hit a PID that answers nothing.
        let mut v = vehicle(ScenarioId::Healthy);
        for base in [0x00u8, 0x20, 0x40, 0x60] {
            let replies = v.handle(0x7E0, &[0x01, base]);
            if replies.is_empty() {
                continue;
            }
            let advertised = decode_supported_pids(base, &replies[0].payload[2..]).unwrap();
            for pid in advertised {
                if is_mask_pid(pid) {
                    continue;
                }
                let answer = v.handle(0x7E0, &[0x01, pid]);
                assert!(
                    !answer.is_empty(),
                    "PID {pid:02X} is advertised as supported but nothing answers it"
                );
                assert_eq!(answer[0].payload[1], pid, "wrong PID echoed");
            }
        }
    }

    #[test]
    fn the_engine_controller_reports_the_vin() {
        let mut v = vehicle(ScenarioId::Healthy);
        let replies = v.handle(0x7DF, &[0x09, 0x02]);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].response_id, 0x7E8);
        // payload = 49 02 <NODI> <17 chars>
        let vin = decode_vin(&replies[0].payload[2..]).unwrap();
        assert_eq!(vin, SIMULATED_VIN);
    }

    #[test]
    fn dtc_services_report_the_scenario_codes_with_a_can_count_byte() {
        let mut v = vehicle(ScenarioId::DpfRegen);
        let stored = v.handle(0x7E0, &[0x03]).remove(0).payload;
        assert_eq!(stored[0], 0x43);
        assert_eq!(stored[1], 2, "count byte");
        let codes = decode_dtc_list(&stored[2..]).unwrap();
        assert_eq!(codes, vec!["P2463", "P242F"]);

        let pending = v.handle(0x7E0, &[0x07]).remove(0).payload;
        assert_eq!(decode_dtc_list(&pending[2..]).unwrap(), vec!["P2002"]);

        let permanent = v.handle(0x7E0, &[0x0A]).remove(0).payload;
        assert_eq!(decode_dtc_list(&permanent[2..]).unwrap(), vec!["P2463"]);
    }

    #[test]
    fn a_healthy_vehicle_reports_an_empty_dtc_list_rather_than_silence() {
        let mut v = vehicle(ScenarioId::Healthy);
        let stored = v.handle(0x7E0, &[0x03]).remove(0).payload;
        assert_eq!(stored, vec![0x43, 0x00]);
    }

    #[test]
    fn the_freeze_frame_reports_the_causing_code_and_frozen_values() {
        let mut v = vehicle(ScenarioId::DpfRegen);
        let dtc = v.handle(0x7E0, &[0x02, 0x02, 0x00]).remove(0).payload;
        assert_eq!(&dtc[..3], &[0x42, 0x02, 0x00]);
        assert_eq!(aim_protocols::decode_dtc(dtc[3], dtc[4]), "P2463");

        let rpm = v.handle(0x7E0, &[0x02, 0x0C, 0x00]).remove(0).payload;
        let raw = u16::from_be_bytes([rpm[3], rpm[4]]) as f64 / 4.0;
        // The frozen rpm is the idle speed at the time of the fault, not the
        // raised idle the truck is running at now.
        assert!((raw - 748.0).abs() < 1.0, "frozen rpm was {raw}");
    }

    #[test]
    fn a_healthy_vehicle_has_no_freeze_frame_to_give() {
        let mut v = vehicle(ScenarioId::Healthy);
        assert!(v.handle(0x7E0, &[0x02, 0x0C, 0x00]).is_empty());
    }

    #[test]
    fn an_unknown_service_gets_a_negative_response_not_silence() {
        let mut v = vehicle(ScenarioId::Healthy);
        let replies = v.handle(0x7E0, &[0x22, 0xF1, 0x90]);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].payload, vec![0x7F, 0x22, 0x11]);
    }

    #[test]
    fn a_silent_bus_answers_nothing_at_all() {
        let mut v = vehicle(ScenarioId::BusSilent);
        assert!(v.handle(0x7DF, &[0x01, 0x00]).is_empty());
        assert!(v.handle(0x7DF, &[0x09, 0x02]).is_empty());
        assert!(v.handle(0x7E0, &[0x03]).is_empty());
    }

    #[test]
    fn live_values_move_between_requests_but_are_reproducible() {
        let mut a = vehicle(ScenarioId::Healthy);
        let mut b = vehicle(ScenarioId::Healthy);
        let mut first = Vec::new();
        let mut second = Vec::new();
        for _ in 0..25 {
            first.push(a.handle(0x7E0, &[0x01, 0x0C]).remove(0).payload);
            second.push(b.handle(0x7E0, &[0x01, 0x0C]).remove(0).payload);
        }
        assert_eq!(first, second, "the simulator must be reproducible");
        assert!(
            first.iter().collect::<std::collections::BTreeSet<_>>().len() > 3,
            "live values should actually move"
        );
    }

    #[test]
    fn clearing_codes_works_but_is_recorded_so_the_gate_can_be_proven() {
        let mut v = vehicle(ScenarioId::DpfRegen);
        assert!(!v.dtcs_cleared);
        let reply = v.handle(0x7E0, &[0x04]);
        assert_eq!(reply[0].payload, vec![0x44]);
        assert!(v.dtcs_cleared);
        let stored = v.handle(0x7E0, &[0x03]).remove(0).payload;
        assert_eq!(stored, vec![0x43, 0x00]);
    }

    #[test]
    fn service_09_records_are_fixed_width() {
        let mut v = vehicle(ScenarioId::Healthy);
        let calid = v.handle(0x7E0, &[0x09, 0x04]).remove(0).payload;
        assert_eq!(calid.len(), 3 + 16);
        let name = v.handle(0x7E0, &[0x09, 0x0A]).remove(0).payload;
        assert_eq!(name.len(), 3 + 20);
        let cvn = v.handle(0x7E0, &[0x09, 0x06]).remove(0).payload;
        assert_eq!(cvn.len(), 3 + 4);
    }
}
