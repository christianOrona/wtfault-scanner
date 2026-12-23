//! The diagnostic service: the deterministic core the whole app runs through.
//!
//! Every vehicle operation in the product is a method here, and every one of
//! them follows the same five steps:
//!
//! 1. **Record the intent.** A `tool_invoked` event names the operation, its
//!    arguments and who asked — before anything reaches the vehicle.
//! 2. **Authorize.** The [`SafetyGate`] decides. An unknown operation is
//!    rejected, not attempted. The decision is recorded either way.
//! 3. **Talk to the vehicle** through the adapter, which records every command
//!    and reply into the same event log.
//! 4. **Decode** with the data-driven decoders, so every value carries its raw
//!    bytes, decoder id and verification status.
//! 5. **Persist and return** a [`ToolResult`] — the §7 envelope, identical
//!    whether the caller is the UI, a test, or the future agent runtime.
//!
//! That last point is the seam the handoff asks for. When the agent runtime is
//! built it does not get a new path to the vehicle; it calls these same
//! methods, through the same gate, producing the same recorded evidence.

use crate::identity::VehicleIdentity;
use crate::recorder::SessionRecorder;
use crate::wire::Wire;
use aim_adapter::{DiagnosticAdapter, EcuMessage, RequestTarget, VehicleBus};
use aim_decoders::{Authority, DecoderSet, KnowledgeProvider};
use aim_protocols::{
    decode_dtc_list, decode_monitor_response, decode_supported_pids, strip_dtc_count, ObdRequest,
    ObdResponse, Service,
};
use aim_safety::{
    AuditRecord, Authorization, HumanApproval, InitiatorKind, OperationRequest, SafetyGate,
    VehicleConditions,
};
use aim_session::{measurement_from, SessionStore};
use aim_types::{
    now, AdapterCapabilities, AdapterHealth, AimError, AimResult, ConnectionId, ConnectionState,
    DecodedValue, DtcRecord, DtcStatus, ErrorCode, EventKind, Module, ModuleIdentity, SessionId,
    ToolResult, Value, Vehicle, Warning,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Capability ids, matching [`aim_safety::CapabilityRegistry::phase1`].
pub mod capabilities {
    /// Open and initialize the adapter link.
    pub const CONNECT: &str = "adapter.connect";
    /// Close the adapter link.
    pub const DISCONNECT: &str = "adapter.disconnect";
    /// Read adapter link health.
    pub const HEALTH: &str = "adapter.health";
    /// Read VIN and calibration identifiers.
    pub const IDENTIFY_VEHICLE: &str = "obd2.identify_vehicle";
    /// Discover responding ECUs.
    pub const SCAN_MODULES: &str = "obd2.scan_modules";
    /// Read a module's identity strings.
    pub const MODULE_IDENTITY: &str = "obd2.get_module_identity";
    /// Read stored, pending and permanent DTCs.
    pub const READ_DTCS: &str = "obd2.read_dtcs";
    /// Read freeze frame data.
    pub const READ_FREEZE_FRAME: &str = "obd2.read_freeze_frame";
    /// Read one current-data PID.
    pub const READ_PID: &str = "obd2.read_pid";
    /// Read several PIDs as one sample.
    pub const READ_LIVE_DATA: &str = "obd2.read_live_data";
    /// Enumerate supported PIDs.
    pub const READ_SUPPORTED_PIDS: &str = "obd2.read_supported_pids";
    /// Read service 06 on-board monitor test results.
    pub const READ_MONITOR_TESTS: &str = "obd2.read_monitor_tests";
    /// Discover every module on the bus and read its fault memory.
    pub const SCAN_ALL_MODULES: &str = "obd2.scan_all_modules";
    /// Find out whether a module accepts writes, without writing anything.
    pub const PROBE_WRITE_GATE: &str = "config.probe_write_gate";
    /// Measure what one module supports, without writing to it.
    pub const PROBE_MODULE_CAPABILITIES: &str = "obd2.probe_module_capabilities";
    /// List community signal definitions that might apply to this vehicle.
    pub const LIST_CATALOG_SIGNALS: &str = "obd2.list_catalog_signals";
    /// Ask the vehicle one community-defined signal and report what it says.
    pub const READ_CATALOG_SIGNAL: &str = "obd2.read_catalog_signal";
    /// List configurable features applicable to this vehicle.
    pub const LIST_FEATURES: &str = "config.list_features";
    /// Read one feature's current setting from the vehicle. L0.
    pub const READ_FEATURE: &str = "config.read_feature";
    /// Evaluate a proposed configuration change without applying it.
    pub const PREVIEW_CHANGE: &str = "config.preview_change";
    /// Change one configurable feature. L2, and never reachable by the agent.
    pub const WRITE_FEATURE: &str = "config.write_feature";
    /// Clear DTCs. L1, requiring an explicit confirmation.
    pub const CLEAR_DTCS: &str = "obd2.clear_dtcs";
    /// Import a manufacturer as-built file for the connected vehicle. L0.
    pub const IMPORT_AS_BUILT: &str = "config.import_as_built";
}

/// PIDs a freeze frame is worth reading, in the order a technician wants them.
///
/// Only those the module reports as supported are actually requested, so this
/// is a preference list rather than an assumption about any vehicle.
/// The 11-bit diagnostic address range swept by a full-vehicle scan.
///
/// `0x700..=0x7EF` is where ISO 15765-4 puts diagnostic request identifiers.
/// The legislated emissions block is `0x7E0..=0x7E7`; everything below it is
/// where manufacturers put brakes, body, airbag and the rest, and is exactly
/// the region a code reader never looks at.
///
/// Swept exhaustively rather than from a per-manufacturer list, because a list
/// is a guess about a vehicle and a sweep is a measurement of one.
/// Ends at `0x7FF` rather than `0x7EF`. Measured on a 2019 F-250's secondary
/// bus on 2026-09-11: a module answered TesterPresent at `7F1`, sixteen
/// addresses past where this range used to stop. The old bound was the
/// conventional OBD-II block, and conventions are where modules are *usually*
/// found rather than where they are.
const UDS_SCAN_RANGE: std::ops::RangeInclusive<u16> = 0x700..=0x7FF;

/// Consecutive timeouts before a signal stops being asked for.
///
/// Three, because two can be coincidence on a busy bus and four is another
/// twenty-four seconds of somebody waiting.
/// Something that answered a discovery probe.
///
/// Carries the address it replied from and, when the probe chose one, the
/// address it was asked at. A broadcast cannot know the second and derives it
/// by convention; a sweep knows it because it picked it.
struct Responder {
    /// Address the module replied from.
    address: String,
    /// Address a request should be sent to, where that is known.
    request_address: Option<String>,
}

const SIGNAL_TIMEOUT_STRIKES: usize = 3;

/// The diagnostic request identifiers a full-vehicle scan sweeps, written in
/// the addressing the negotiated protocol actually uses.
///
/// An 11-bit vehicle is swept over [`UDS_SCAN_RANGE`]. A 29-bit vehicle
/// addresses modules as `18DA<target>F1`, and sweeping 11-bit identifiers there
/// reaches nothing at all — which the scan then reports as a vehicle with no
/// modules, rather than as a scan that asked the wrong question. Measured on a
/// 2023 Odyssey, whose two modules sat at `18DAF110` and `18DAF11E` while the
/// 11-bit sweep found nothing in sixty seconds.
fn scan_addresses(protocol: aim_types::ObdProtocol) -> Vec<String> {
    if protocol.is_29_bit() {
        // 0x33 is the functional target, not a module.
        (0x00..=0xFF_u16)
            .filter(|target| *target != 0x33)
            .map(|target| format!("18DA{target:02X}F1"))
            .collect()
    } else {
        // 0x7DF is the functional broadcast and is not a module: probing it
        // produces a reply from every emissions ECU at once.
        UDS_SCAN_RANGE.filter(|addr| *addr != 0x7DF).map(|addr| format!("{addr:03X}")).collect()
    }
}

/// Identifier ranges worth asking a module about, and why.
///
/// There are 65,536 possible identifiers and asking them all would take hours,
/// so this is a curated set rather than an exhaustive one — and what it leaves
/// out is a real limit, not a rounding error.
///
/// The identification block was the only range this used to sweep, which was
/// enough to learn what a module *is* and useless for learning what it can be
/// configured to do. Measured on a 2019 F-250: that range returned the VIN,
/// part numbers and software versions — none of which move when somebody
/// changes a setting, so a capture of it could never show a setting changing.
const DID_SWEEP_RANGES: [(u16, u16, &str); 4] = [
    // ISO 14229 identification. Who this module is.
    (0xF180, 0xF1FF, "identification"),
    // Where Ford keeps configuration blocks. The one mapping this project
    // ships as a worked example is at 0xDE01. Not swept on a vehicle known to
    // be another make: see `FORD_CONFIGURATION`.
    (0xDE00, 0xDEFF, "configuration (Ford)"),
    // System supplier specific. Commonly holds calibration and option bytes.
    (0xFD00, 0xFDFF, "system supplier"),
    // The low end of the manufacturer range, sampled rather than swept: a full
    // pass here is 40,000 identifiers and hours of somebody's evening.
    (0x0100, 0x01FF, "manufacturer (sampled)"),
];

/// The range in [`DID_SWEEP_RANGES`] that is Ford's rather than a standard's.
///
/// On another make it is 256 requests for identifiers that mean something
/// else or nothing, and an empty result that reads as "no configuration".
/// Skipped there and said so; swept when the make is not known, because then
/// nothing says it is not a Ford.
const FORD_CONFIGURATION: u16 = 0xDE00;

/// The second way of asking a module whether it is there.
///
/// `TesterPresent` is the obvious probe and not every module answers it.
/// Measured on a 2019 F-250: the engine controller ignores `0x3E` at `7E0` and
/// answers `0x10 0x01` at the same address, so a sweep that only knows the
/// first concludes the truck has no modules at all — while `read_pid` on that
/// very module returns engine speed.
///
/// Requesting the *default* session is the safe half of a service that can do
/// more: it asks a module to be in the state it is already in. The programming
/// session is never requested anywhere in this build.
/// How long a module is given to send its whole fault memory.
///
/// Not the discovery deadline. A module may answer "pending" first and then
/// send a long list a frame at a time. Measured on a 2023 Honda Odyssey
/// (2026-10-04): the module at `18DAF128` answered pending, announced 163
/// bytes, and had sent 97 of them when the full scan stopped listening at
/// 1.17 s, twice running. The full scan was using the deadline it sweeps
/// addresses with; reading one module on its own always allowed this long.
const FAULT_MEMORY_READ: Duration = Duration::from_millis(2500);

fn scan_was_stopped() -> AimError {
    AimError::new(ErrorCode::Cancelled, "the scan was stopped")
}

/// How far a full scan has got, for a screen to show while it runs, and the way
/// to stop it.
///
/// Atomics rather than a lock: the scan holds the service for minutes, and the
/// whole point of this is to be readable meanwhile.
#[derive(Debug, Default)]
pub struct ScanMonitor {
    running: AtomicBool,
    stop: AtomicBool,
    reading: AtomicBool,
    bus: AtomicUsize,
    buses: AtomicUsize,
    asked: AtomicUsize,
    to_ask: AtomicUsize,
    found: AtomicUsize,
}

/// A [`ScanMonitor`] at one moment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScanProgress {
    /// True once it is reading fault lists rather than looking for computers.
    pub reading: bool,
    /// Which bus it is on, counted from one.
    pub bus: usize,
    /// How many buses there are to do.
    pub buses: usize,
    /// Addresses, or computers when reading, done on this bus.
    pub asked: usize,
    /// How many there are to do on this bus.
    pub to_ask: usize,
    /// Computers that have answered, on every bus so far.
    pub found: usize,
}

impl ScanMonitor {
    /// How far the scan has got, or `None` when none is running.
    pub fn progress(&self) -> Option<ScanProgress> {
        self.running.load(Ordering::Relaxed).then(|| ScanProgress {
            reading: self.reading.load(Ordering::Relaxed),
            bus: self.bus.load(Ordering::Relaxed),
            buses: self.buses.load(Ordering::Relaxed),
            asked: self.asked.load(Ordering::Relaxed),
            to_ask: self.to_ask.load(Ordering::Relaxed),
            found: self.found.load(Ordering::Relaxed),
        })
    }

    /// Ask the scan to stop. It does so before its next request, which leaves
    /// the adapter free within a second or two.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether somebody asked the scan to stop.
    pub fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Forget an earlier request to stop, before starting something new.
    pub fn clear_stop(&self) {
        self.stop.store(false, Ordering::Relaxed);
    }

    fn begin(&self) {
        self.clear_stop();
        self.found.store(0, Ordering::Relaxed);
        self.asked.store(0, Ordering::Relaxed);
        self.to_ask.store(0, Ordering::Relaxed);
        self.reading.store(false, Ordering::Relaxed);
        self.running.store(true, Ordering::Relaxed);
    }

    fn finish(&self) {
        self.running.store(false, Ordering::Relaxed);
    }

    fn on_bus(&self, bus: usize, buses: usize) {
        self.bus.store(bus, Ordering::Relaxed);
        self.buses.store(buses, Ordering::Relaxed);
    }

    fn looking_at(&self, addresses: usize) {
        self.reading.store(false, Ordering::Relaxed);
        self.asked.store(0, Ordering::Relaxed);
        self.to_ask.store(addresses, Ordering::Relaxed);
    }

    fn reading(&self, computers: usize) {
        self.asked.store(0, Ordering::Relaxed);
        self.to_ask.store(computers, Ordering::Relaxed);
        self.reading.store(true, Ordering::Relaxed);
    }

    fn asked_one(&self) {
        self.asked.fetch_add(1, Ordering::Relaxed);
    }

    fn found_one(&self) {
        self.found.fetch_add(1, Ordering::Relaxed);
    }
}

/// How long a finished full scan is handed to the assistant instead of being
/// run again.
///
/// A full scan takes a minute or two and asks every module on the vehicle.
/// The assistant's inspection used to run its own, whether or not the person
/// had just run one on the Full scan screen, and the screen never saw the
/// assistant's. Two scans of the same parked car a few minutes apart say the
/// same thing. Half an hour is long enough to cover a sitting at the car and
/// short enough that a scan from before a drive is not passed off as current.
/// Clearing codes ends it at once, because that is the one thing here that
/// changes what a scan would find.
const FULL_SCAN_STAYS_FRESH: Duration = Duration::from_secs(30 * 60);

/// How far a full scan looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Every diagnostic address there is.
    Everything,
    /// The modules this vehicle is on record as having.
    Known {
        /// The second bus was searched before and nobody was there.
        nothing_on_second_bus: bool,
    },
}

impl Reach {
    fn as_str(&self) -> &'static str {
        match self {
            Reach::Everything => "everything",
            Reach::Known { .. } => "known",
        }
    }
}

/// A full scan this session finished, kept so it is done once and seen
/// everywhere.
#[derive(Debug, Clone)]
pub struct FinishedScan {
    /// The scan, exactly as it was returned to whoever ran it.
    pub result: ToolResult,
    /// Who ran it: `user:...` for a person, `agent:...` for the assistant.
    pub by: String,
    taken: Instant,
}

impl FinishedScan {
    /// How long ago it finished.
    pub fn age(&self) -> Duration {
        self.taken.elapsed()
    }
}

/// How long a module is given to answer one identification identifier.
const IDENTITY_READ: Duration = Duration::from_millis(1000);

/// The identifiers a module is asked for when its software identity is read,
/// and what each one is.
///
/// These are the identification identifiers ISO 14229-1 itself defines
/// (Annex C), the same on every manufacturer, read with service 0x22 in the
/// session the module is already in. Nothing here is a manufacturer's own
/// identifier: those are not guessed at, and a module that keeps its software
/// identity somewhere else is reported as not having given one.
///
/// `F18C`, the module's serial number, is left out on purpose. It names one
/// physical unit, nothing is matched on it, and it is not this app's to
/// collect.
///
/// In the order asked. Asking stops at a module that stops answering, so the
/// ones a file is most often matched on come first: part, software and
/// hardware numbers. Those six are also the ones the ordinary scan already
/// asks, which is why a recording of a real scan can check this read as far
/// as them.
const SOFTWARE_IDENTITY_DIDS: [(u16, aim_calibration::Field); 13] = {
    use aim_calibration::Field::*;
    [
        (0xF187, PartNumber),
        (0xF188, SoftwareNumber),
        (0xF191, HardwareNumber),
        (0xF18A, Supplier),
        (0xF195, SoftwareVersion),
        (0xF197, ModuleName),
        (0xF180, BootSoftwareId),
        (0xF181, SoftwareNumber),
        (0xF182, ApplicationDataId),
        (0xF189, SoftwareVersion),
        (0xF192, HardwareNumber),
        (0xF193, HardwareVersion),
        (0xF194, SoftwareNumber),
    ]
};

/// What a module's refusal of an identifier means, when the reply is one.
///
/// "I have no such identifier", "I do not do this service" and "not this
/// sub-function" are the module saying the thing is not there. Every other
/// refusal leaves open that it is. The two are different facts about a
/// vehicle and are kept apart: a module with no verification number and a
/// module that will not give one just now call for different next steps.
fn refusal_of(reply: &[u8]) -> Option<(aim_calibration::NotGiven, String)> {
    let [0x7F, _service, code, ..] = reply else { return None };
    let state = match code {
        0x31 | 0x11 | 0x12 => aim_calibration::NotGiven::NotSupported,
        _ => aim_calibration::NotGiven::Refused,
    };
    Some((
        state,
        format!(
            "the module refused: {}",
            aim_protocols::NegativeResponseCode::from_byte(*code).description()
        ),
    ))
}

/// Bytes as lowercase hex, for keeping beside whatever was read out of them.
fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// How many requests in a row a bus may fail to carry before a sweep of it
/// stops.
///
/// `CAN ERROR` in answer to a request is not a module saying no. It is the
/// adapter saying the frame was never acknowledged, which means nothing at all
/// is on those wires at that bit rate, and the next address will be told the
/// same. Measured on a 2023 Honda Odyssey (2026-10-04), which has nothing on
/// pins 3 and 11: one module scan and two full scans sent 1,602 probes there,
/// every one answered `CAN ERROR`, and each full scan spent about a minute of
/// its two doing it.
///
/// More than one, because a single bus error does happen on a bus that is
/// alive: ten in 12,794 replies on a 2019 F-250.
const UNCARRIED_BEFORE_A_SWEEP_STOPS: usize = 3;

/// True for the error a request gets when the bus did not carry it.
fn bus_did_not_carry(e: &AimError) -> bool {
    e.code == ErrorCode::AdapterError
}

fn fallback_probe() -> Vec<u8> {
    aim_protocols::UdsRequest::diagnostic_session_control(0x01).to_bytes()
}

/// Whether a request identifier falls in the legislated emissions block.
///
/// Defined for 11-bit addressing as `0x7E0..=0x7E7`. ISO 15765-4 gives 29-bit
/// addressing no equivalent contiguous block, so rather than invent one the
/// question is left unanswered there.
fn in_legislated_range(request_addr: &str) -> serde_json::Value {
    if request_addr.len() != 3 {
        return serde_json::Value::Null;
    }
    match u16::from_str_radix(request_addr, 16) {
        Ok(addr) => serde_json::json!((0x7E0..=0x7E7).contains(&addr)),
        Err(_) => serde_json::Value::Null,
    }
}

/// Whether the address sweep read a module's emissions codes: `false` where it
/// may keep some, `null` where it keeps none.
///
/// The sweep asks every module one question, UDS `0x19`. A module in the
/// legislated block also keeps the codes a code reader shows (stored, pending
/// and permanent: services 03, 07 and 0A) and the sweep does not ask for
/// those. A module on the legislated bus whose address does not rule it out of
/// that block is treated as one that may.
///
/// Reproduced on the simulated F-250 on 2026-10-05: the engine module held
/// P2463, P242F and P2002 and an empty UDS fault memory. The scan listed it
/// with no faults, and the assistant, having read only the scan, told an owner
/// there was nothing in the engine module. An empty list has to say which
/// question it is the answer to.
fn emissions_codes_read_by_sweep(bus: VehicleBus, request_addr: &str) -> serde_json::Value {
    let may_keep_them =
        bus.answers_obd2() && in_legislated_range(request_addr) != serde_json::json!(false);
    match may_keep_them {
        true => serde_json::json!(false),
        false => serde_json::Value::Null,
    }
}

/// The wire a pre-CAN protocol runs on, by its connector pins.
///
/// `None` for CAN, and for a protocol not yet known: the label for those is the
/// bus's own.
fn legacy_wire(protocol: aim_types::ObdProtocol) -> Option<&'static str> {
    use aim_types::ObdProtocol::*;
    match protocol {
        J1850Pwm => Some("J1850 PWM bus (pins 2 and 10)"),
        J1850Vpw => Some("J1850 VPW bus (pin 2)"),
        Iso9141_2 | Iso14230KwpSlow | Iso14230KwpFast => Some("K-line (pin 7)"),
        _ => None,
    }
}

const FREEZE_FRAME_PIDS: [u8; 14] =
    [0x03, 0x04, 0x05, 0x0B, 0x0C, 0x0D, 0x0F, 0x10, 0x11, 0x1F, 0x21, 0x2F, 0x33, 0x42];

/// What one UDS exchange produced, kept as three distinct outcomes.
///
/// How many times the record is read after a write before its state is
/// called unknown.
const READ_BACK_ATTEMPTS: usize = 3;

/// How long a module is given between those reads, and before the first of
/// them when it has not said the write was done.
const READ_BACK_PAUSE: Duration = Duration::from_millis(250);

/// What came back to a configuration write.
///
/// This is what the module *said*, which is one fact. What the record holds
/// afterwards is another, and only the second decides what is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteReply {
    /// A positive response naming the identifier that was written.
    Accepted,
    /// A negative response that is the module's last word.
    Refused(aim_protocols::NegativeResponseCode),
    /// "Still working on it", and then nothing before the adapter stopped
    /// listening.
    Pending,
    /// Nothing that can be read as an answer to the write.
    NoAnswer,
}

impl WriteReply {
    /// Read the replies to a write of `did`, from `from` when that is known.
    fn of(replies: &[EcuMessage], did: u16, from: Option<&str>) -> WriteReply {
        let accepted = aim_protocols::UdsService::WriteDataByIdentifier.response_id();
        let mut pending = false;
        let mut refused = None;
        for m in replies {
            if from.is_some_and(|a| !m.address.eq_ignore_ascii_case(a)) {
                continue;
            }
            // 0x6E, then the identifier echoed. A positive response to some
            // other identifier is not an answer to this write.
            if m.payload.first() == Some(&accepted)
                && m.payload.get(1..3) == Some(&did.to_be_bytes()[..])
            {
                return WriteReply::Accepted;
            }
            if let Ok(aim_protocols::UdsResponse::Negative { nrc, .. }) =
                aim_protocols::UdsResponse::parse(&m.payload)
            {
                if nrc.is_response_pending() {
                    pending = true;
                } else {
                    refused = Some(nrc);
                }
            }
        }
        match (refused, pending) {
            (Some(nrc), _) => WriteReply::Refused(nrc),
            (None, true) => WriteReply::Pending,
            (None, false) => WriteReply::NoAnswer,
        }
    }

    /// Stable name for results and the flight recorder.
    fn code(&self) -> &'static str {
        match self {
            WriteReply::Accepted => "accepted",
            WriteReply::Refused(_) => "refused",
            WriteReply::Pending => "pending",
            WriteReply::NoAnswer => "no_answer",
        }
    }
}

/// "Refused" and "no answer" are different facts and must not collapse into
/// each other: a refusal means the module is there and said no, and carries a
/// reason worth showing.
enum UdsOutcome {
    Positive(Vec<u8>),
    Refused(aim_protocols::NegativeResponseCode),
    NoAnswer(String),
}

impl UdsOutcome {
    fn is_positive(&self) -> bool {
        matches!(self, UdsOutcome::Positive(_))
    }

    /// The stable refusal code, when the module gave a reason.
    fn refusal_code(&self) -> Option<&'static str> {
        match self {
            UdsOutcome::Refused(nrc) => Some(nrc.refusal().code()),
            _ => None,
        }
    }

    /// What happened, in language meant for a person.
    ///
    /// When the module named the condition rather than only that one was
    /// wrong, the instruction comes with it. `conditionsNotCorrect` leaves
    /// somebody guessing; `engineIsRunning` tells them to turn the key, and
    /// reporting only the classification would throw that away.
    fn detail(&self) -> Option<String> {
        match self {
            UdsOutcome::Positive(_) => None,
            UdsOutcome::Refused(nrc) => Some(match nrc.what_to_change() {
                Some(fix) => format!("{} {fix}", nrc.refusal().explain()),
                None => nrc.refusal().explain().to_string(),
            }),
            UdsOutcome::NoAnswer(why) => Some(why.clone()),
        }
    }
}

/// What reading one module's fault memory produced.
///
/// Carries *why* a module declined rather than only that it did. A module that
/// answers `securityAccessDenied` has said it has fault memory and will not show
/// it; one that answers `serviceNotSupported` has said it does not keep any.
/// Collapsing both to "did not answer" throws away the difference.
#[derive(Debug, Default)]
struct DtcReadOutcome {
    dtcs: Vec<serde_json::Value>,
    /// The same faults in the shape the session record takes.
    reports: Vec<DtcReport>,
    /// Records whose status bits describe no fault, left out of both lists.
    not_faults: usize,
    /// Human-readable note, when something other than a clean read happened.
    note: Option<String>,
    /// The refusal, classified, when the module gave a reason.
    refusal: Option<aim_protocols::RefusalKind>,
    /// Set when the module's list stopped before its end. What is in `dtcs`
    /// arrived; the rest did not.
    cut_off: Option<String>,
}

impl DtcReadOutcome {
    fn refused(note: String, refusal: Option<aim_protocols::RefusalKind>) -> DtcReadOutcome {
        DtcReadOutcome {
            dtcs: Vec::new(),
            reports: Vec::new(),
            not_faults: 0,
            note: Some(note),
            refusal,
            cut_off: None,
        }
    }
}

/// One module's fault memory, read with UDS 0x19.
struct UdsFaultRead {
    /// The records with a fault bit set.
    reports: Vec<DtcReport>,
    /// Records whose status bits describe no fault.
    not_faults: usize,
    /// The flight-recorder event holding the reply.
    evidence: Option<i64>,
    /// Set when the list stopped partway: `reports` arrived, and this says
    /// how much did not.
    cut_off: Option<String>,
}

const FAULT_LISTS_UNREAD: &str = "no_fault_lists_read";
const FAULT_LISTS_PARTLY_READ: &str = "modules_without_fault_memory";

/// What to say when `unread` of `found` modules did not hand over a fault list.
///
/// Every one of them is a caution: zero faults is then no information, and
/// must not read as a clean result. Some of them is ordinary and informational.
fn fault_list_warning(unread: usize, found: usize) -> Option<Warning> {
    if unread == 0 {
        None
    } else if unread == found {
        Some(Warning::caution(
            FAULT_LISTS_UNREAD,
            format!(
                "{unread} modules answered the discovery probe and none of them answered the \
                 fault request, so nothing is known about their stored faults. No faults found \
                 here is not the same as no faults."
            ),
        ))
    } else {
        Some(Warning::info(
            FAULT_LISTS_PARTLY_READ,
            format!(
                "{unread} of {found} modules answered the discovery probe but not the fault \
                 request. That is normal: not every module implements the standard fault \
                 service, and some only answer it in a diagnostic session this build does not \
                 open."
            ),
        ))
    }
}

/// What to say about a fault list a module began and did not finish.
///
/// A UDS 0x19 0x02 reply is `59 02 <availability>` and then four bytes per
/// record, so the lengths say how many records there were and how many came.
fn cut_off_note(module_key: &str, cut: aim_adapter::CutOff, faults: usize) -> String {
    let records = |bytes: usize| bytes.saturating_sub(3) / 4;
    let (announced, received) = (records(cut.announced), records(cut.received));
    format!(
        "{module_key} began a fault list of {} bytes (about {announced} records) and stopped \
         after {}. The {received} records that arrived were read, {faults} of them faults; the \
         other {} never arrived, so this is not its whole fault memory. Reading the module \
         again may get the rest.",
        cut.announced,
        cut.received,
        announced.saturating_sub(received)
    )
}

/// What one operation produced, before it is wrapped in the §7 envelope.
#[derive(Debug, Default)]
struct Payload {
    values: Vec<DecodedValue>,
    data: Option<serde_json::Value>,
    warnings: Vec<Warning>,
    evidence: Option<i64>,
    module: Option<String>,
}

impl Payload {
    fn with_data(data: serde_json::Value) -> Self {
        Payload { data: Some(data), ..Default::default() }
    }
}

/// A decoded DTC as the API and the future agent see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DtcReport {
    /// SAE J2012 code.
    pub code: String,
    /// Which service reported it.
    pub status: DtcStatus,
    /// Module that reported it.
    pub module: String,
    /// Description from the catalog, or `None` when the code is not in it.
    /// The core never invents one.
    pub description: Option<String>,
    /// Structural decoding, always available even for an unlisted code.
    pub structural_summary: String,
    /// How it failed, from the code's failure type byte, when the module gave
    /// a standard one. Only three-byte codes (`C1001-78`) carry it.
    #[serde(default)]
    pub failure_type: Option<String>,
    /// Whether it is happening right now, when the module says. The OBD-II code
    /// services do not say; a module read over UDS does, for each code.
    #[serde(default)]
    pub failing_now: Option<bool>,
    /// Whether the module asks for a warning light for this one, when it says.
    #[serde(default)]
    pub warning_lamp: Option<bool>,
    /// Whether the description came from a validated entry.
    pub verification: aim_types::VerificationStatus,
    /// Whether this is a generic SAE code rather than manufacturer-specific.
    pub is_generic: bool,
    /// Roughly where on a vehicle this lives, when the standard places it.
    ///
    /// A zone, never a point, and `unknown` for everything the standard does
    /// not place — which is most manufacturer-specific codes. This project has
    /// part locations for no vehicle and will not invent one; what it can say
    /// is that a catalyst fault is in the exhaust, which is true of every
    /// vehicle ever built because that is where a catalyst has to be.
    pub region: aim_decoders::Region,
    /// The kind of part this is about, when the standard gives the code to
    /// one: what it looks like and where to look. A description of that kind
    /// of part, never of the one on this vehicle.
    #[serde(default)]
    pub part: Option<aim_decoders::Part>,
}

/// The service.
pub struct DiagnosticService {
    /// The adapter, behind the one type that decides what may be sent to it.
    adapter: Wire,
    store: SessionStore,
    decoders: Arc<DecoderSet>,
    gate: SafetyGate,
    session: aim_types::Session,
    recorder: Arc<SessionRecorder>,
    connection_id: Option<ConnectionId>,
    conditions: VehicleConditions,
    /// Per-module service 01 support, cached after the first enumeration.
    supported_pids: BTreeMap<String, Vec<u8>>,
    /// Modules asked for that list on a read's behalf, answered or not. One
    /// that did not answer is not asked again before every sample.
    pid_list_asked: BTreeSet<String>,
    /// Per-module service 06 monitor support, cached the same way. Without
    /// this a repeated visit to the Inspect screen re-walks the whole mask
    /// chain and puts dozens of extra requests on the bus.
    supported_mids: BTreeMap<String, Vec<u8>>,
    /// Identification records read from each module, keyed by data identifier.
    ///
    /// The sweep that reads these was reporting them once and forgetting them,
    /// which is how a truck could tell us its ECU software number and its
    /// supplier and have none of it survive the screen it was shown on. Kept
    /// per module because two modules answering the same identifier with
    /// different values is a fact about the vehicle, not a conflict to resolve.
    identification: BTreeMap<String, BTreeMap<u16, String>>,
    vehicle: Option<Vehicle>,
    /// Set when any reply this session arrived incomplete. Evidence about the
    /// adapter, consumed by the configuration-change checks.
    saw_truncated_response: bool,
    /// Module request addresses whose write gate has been measured open this
    /// session. Evidence that a write may be *attempted*, never that one works.
    write_gate_open: std::collections::BTreeSet<String>,
    /// Consecutive timeouts per module and signal, so a parameter that has
    /// repeatedly failed to answer stops being asked.
    ///
    /// Measured from real sessions: three PIDs each hit the six-second request
    /// ceiling across roughly 1,350 requests. A parameter that has timed out
    /// three times running is not about to start answering, and every retry
    /// costs six seconds of somebody standing next to a vehicle.
    signal_timeouts: BTreeMap<String, usize>,
    /// What each engine module said it burns (PID 0x51), once it has said.
    /// A procedure check is polled while somebody works towards a state, and
    /// the fuel does not change in between.
    fuel_types: BTreeMap<String, Option<String>>,
    reference_year: u16,
    /// The last full scan that succeeded in this session.
    last_full_scan: Option<FinishedScan>,
    /// The calibration files on this computer, when this build has a place
    /// for them. Looking through them never touches the vehicle.
    calibration_library: Option<aim_calibration::Library>,
    /// How far a full scan has got, and whether somebody asked it to stop.
    monitor: Arc<ScanMonitor>,
}

impl DiagnosticService {
    /// Start a session and attach the flight recorder to `adapter`.
    ///
    /// The session exists before the adapter is used, so there is nowhere for
    /// unrecorded traffic to hide.
    pub fn start(
        mut adapter: Box<dyn DiagnosticAdapter>,
        store: SessionStore,
        decoders: Arc<DecoderSet>,
        gate: SafetyGate,
        label: Option<String>,
    ) -> AimResult<DiagnosticService> {
        let session = store.create_session(label)?;
        let recorder = Arc::new(SessionRecorder::new(store.clone(), session.id.clone()));
        adapter.set_observer(recorder.clone());

        Ok(DiagnosticService {
            adapter: Wire::new(adapter),
            store,
            decoders,
            gate,
            session,
            recorder,
            connection_id: None,
            conditions: VehicleConditions::unknown(),
            supported_pids: BTreeMap::new(),
            pid_list_asked: BTreeSet::new(),
            supported_mids: BTreeMap::new(),
            identification: BTreeMap::new(),
            vehicle: None,
            saw_truncated_response: false,
            write_gate_open: std::collections::BTreeSet::new(),
            signal_timeouts: BTreeMap::new(),
            fuel_types: BTreeMap::new(),
            reference_year: 2026,
            last_full_scan: None,
            calibration_library: None,
            monitor: Arc::new(ScanMonitor::default()),
        })
    }

    /// Say where calibration files are kept on this computer, so that
    /// [`DiagnosticService::find_calibration`] has somewhere to look.
    pub fn set_calibration_library(&mut self, library: Option<aim_calibration::Library>) {
        self.calibration_library = library;
    }

    /// The handle that says how far a full scan has got and can stop it.
    ///
    /// Kept by whoever wants to know while a scan is running, which is exactly
    /// when the service itself cannot be asked.
    pub fn scan_monitor(&self) -> Arc<ScanMonitor> {
        Arc::clone(&self.monitor)
    }

    /// Put a newly fetched set of community definitions in force.
    ///
    /// Everything else a session decodes with stays what it was when the
    /// session began, so that a reading never changes meaning halfway through
    /// its record. These are the exception because they are looked up by the
    /// car's identity, which is only known once the session has begun, and
    /// because every reading taken with one records which definition it was.
    pub fn use_catalog(&mut self, catalog: aim_decoders::catalog::SignalCatalog) {
        let mut set = (*self.decoders).clone();
        set.catalog = catalog;
        self.decoders = Arc::new(set);
    }

    /// The definitions this session decodes with.
    pub fn decoders(&self) -> &DecoderSet {
        &self.decoders
    }

    /// The session this service records into.
    pub fn session_id(&self) -> &SessionId {
        &self.session.id
    }

    /// The session record.
    pub fn session(&self) -> &aim_types::Session {
        &self.session
    }

    /// The store, for read-only queries by the API.
    pub fn store(&self) -> &SessionStore {
        &self.store
    }

    /// The safety gate, so the API can publish the capability list.
    pub fn gate(&self) -> &SafetyGate {
        &self.gate
    }

    /// Adapter link state.
    pub fn state(&self) -> ConnectionState {
        self.adapter.state()
    }

    /// Adapter link health.
    pub fn health(&self) -> AdapterHealth {
        self.adapter.health()
    }

    /// Observed adapter capabilities.
    pub fn capabilities(&self) -> AdapterCapabilities {
        self.adapter.capabilities()
    }

    /// Adapter descriptor, e.g. `COM5` or `sim:dpf-regen`.
    pub fn adapter_descriptor(&self) -> String {
        self.adapter.descriptor()
    }

    /// The identified vehicle, when one has been read.
    pub fn vehicle(&self) -> Option<&Vehicle> {
        self.vehicle.as_ref()
    }

    /// Everything established about this vehicle, with the evidence for each.
    ///
    /// All of this was already being collected and then scattered: the VIN
    /// decode lived on the vehicle record, the calibration identifiers on
    /// whichever modules happened to report them, the protocol on the adapter.
    /// Anything wanting to answer "is this definition about *this* vehicle"
    /// had to reach into three places and then guess about the gaps.
    ///
    /// Gaps are the point as much as the facts are. A vehicle whose model was
    /// never established says so here, rather than presenting an empty field
    /// that reads like a checked-and-found-nothing.
    pub fn identity(&self) -> VehicleIdentity {
        let modules = self.store.modules(&self.session.id).unwrap_or_default();
        let mut identity = VehicleIdentity::assemble(self.vehicle.as_ref(), &modules);
        for (module_key, records) in &self.identification {
            identity.record_identifiers(module_key, records);
        }
        for (module_key, pids) in &self.supported_pids {
            identity.record_supported_parameters(module_key, pids);
        }
        crate::lookup::merge_cached_vpic(&mut identity, &self.store);
        identity
    }

    /// The as-built file held for the connected vehicle, when there is one.
    ///
    /// Loaded from storage on each call rather than cached: it is imported
    /// mid-session, and a cache that missed the import would be quietly wrong
    /// for the rest of the session.
    pub fn as_built(&self) -> Option<aim_decoders::AsBuiltData> {
        let identity = self.identity();
        let vin = identity.settled("vin")?;
        let stored = self.store.as_built(vin).ok().flatten()?;
        serde_json::from_value(stored.data).ok()
    }

    // ------------------------------------------------------------ knowledge

    /// Record something established about the connected vehicle.
    ///
    /// Needs a settled VIN: knowledge is keyed on the vehicle it is about, and
    /// a finding filed against an unidentified truck would be a finding nobody
    /// could ever attribute or trust.
    ///
    /// `authority` says whose word this is, and it cannot be one of the
    /// authorities this application gives its own measurements. Those are
    /// written only by code that took the measurement. A finding that arrived
    /// from outside under one of them would be a sentence somebody typed,
    /// filed as something read off the vehicle, and at least one safety check
    /// reads those.
    pub fn record_finding(
        &mut self,
        subject: &str,
        outcome: aim_session::FindingOutcome,
        claim: &str,
        evidence: &str,
        authority: &str,
    ) -> AimResult<()> {
        if crate::knowledge::is_measurement_authority(authority) {
            return Err(AimError::bad_request(format!(
                "{authority:?} is how this application marks what it measured itself, and \
                 cannot be claimed for a finding recorded from outside. Record it as {:?}.",
                crate::knowledge::USER_STATEMENT
            )));
        }
        self.record_finding_as(subject, outcome, claim, evidence, authority)
    }

    fn record_finding_as(
        &mut self,
        subject: &str,
        outcome: aim_session::FindingOutcome,
        claim: &str,
        evidence: &str,
        authority: &str,
    ) -> AimResult<()> {
        let identity = self.identity();
        let Some(vin) = identity.settled("vin") else {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                "nothing can be recorded about a vehicle whose VIN is not established",
            ));
        };
        let finding = aim_session::Finding {
            subject: subject.to_string(),
            outcome,
            claim: claim.to_string(),
            evidence: evidence.to_string(),
            authority: authority.to_string(),
            observed_at: aim_types::now().to_rfc3339(),
            session_id: Some(self.session.id.to_string()),
        };
        self.store.record_finding(vin, &finding)
    }

    /// Record a finding without letting it break anything.
    ///
    /// Everything that learns something calls this, so it must never turn a
    /// successful diagnostic operation into a failed one. A vehicle with no
    /// settled VIN, a locked database, a disk that is full: all of them mean
    /// this session teaches nothing, and none of them mean the read the person
    /// asked for should fail.
    ///
    /// Deliberately not returning a result. A caller that could handle a
    /// failure here would have to decide what to do about it, and the answer is
    /// always "carry on".
    fn learned(
        &mut self,
        subject: &str,
        outcome: aim_session::FindingOutcome,
        claim: impl Into<String>,
        evidence: impl Into<String>,
    ) {
        let claim = claim.into();
        if let Err(e) = self.record_finding_as(
            subject,
            outcome,
            &claim,
            &evidence.into(),
            crate::knowledge::MEASURED_THIS_SESSION,
        ) {
            tracing::debug!(error = %e, subject, "nothing recorded about this vehicle");
        }
    }

    /// Everything known about the connected vehicle.
    pub fn knowledge(&self) -> Vec<aim_session::Finding> {
        let identity = self.identity();
        let Some(vin) = identity.settled("vin") else { return Vec::new() };
        self.store.knowledge(vin).unwrap_or_default()
    }

    /// What the knowledge providers are told about this vehicle.
    ///
    /// Derived from [`DiagnosticService::identity`] rather than from the
    /// vehicle record directly, so that a field two sources disagree about is
    /// passed as unknown instead of as one side's answer. A provider given the
    /// wrong VIN answers confidently about a different vehicle; a provider
    /// given no VIN says it has nothing, which is the failure worth having.
    pub fn knowledge_context(&self) -> aim_decoders::VehicleContext {
        (&self.identity()).into()
    }

    /// Vehicle conditions as currently believed, used by precondition checks.
    pub fn conditions(&self) -> &VehicleConditions {
        &self.conditions
    }

    /// Record an operator note in the flight recorder — handoff §19's
    /// "I just unplugged the sensor" case.
    pub fn note(&self, text: impl Into<String>) -> AimResult<i64> {
        self.store.append_event(&self.session.id, EventKind::UserNote { text: text.into() })
    }

    // ------------------------------------------------------------ plumbing

    fn record_invocation(&self, tool: &str, initiator: &str, arguments: serde_json::Value) {
        let _ = self.store.append_event(
            &self.session.id,
            EventKind::ToolInvoked {
                tool: tool.to_string(),
                arguments,
                initiator: initiator.to_string(),
            },
        );
    }

    /// Record a refusal that happened before the gate was reached.
    ///
    /// The tool interface can refuse a call on its own — a tool disabled for
    /// models, whatever the underlying capability permits for a person. That
    /// refusal must still appear in the flight recorder, or the audit trail
    /// would show a request arriving and nothing happening to it, which is the
    /// one shape a log must never have.
    ///
    /// Written as an invocation followed by a rejected decision, so it reads
    /// identically to a gate refusal to anything consuming the log. The record
    /// is the gate's own, so its level is the capability's: this used to write
    /// `L2` whatever was refused, and a refused `clear_dtcs`, which is L1, went
    /// into the trail as something it was not.
    pub fn record_refusal(
        &self,
        tool: &str,
        capability: &str,
        initiator: &str,
        reason: &str,
        arguments: serde_json::Value,
    ) {
        self.record_invocation(tool, initiator, arguments);
        self.record_decision(&self.gate.refusal(capability, initiator, reason));
    }

    /// Write one safety decision to the flight recorder. The only place that
    /// does, so every decision in the trail has the same source.
    fn record_decision(&self, audit: &AuditRecord) {
        let _ = self.store.append_event(
            &self.session.id,
            EventKind::SafetyDecision {
                operation: audit.operation.clone(),
                level: audit.level,
                allowed: audit.allowed,
                initiator: audit.initiator.clone(),
                confirmed: audit.confirmed,
                approval: audit.approval.clone(),
                reason: audit.reason.clone(),
            },
        );
    }

    /// Ask the gate about something that only reads.
    fn authorize(&mut self, capability: &str, initiator: &str) -> AimResult<Authorization> {
        self.decide(OperationRequest::new(capability, initiator))
    }

    /// Ask the gate about something that changes the vehicle.
    ///
    /// `subject` is what this call would actually act on, built from its own
    /// arguments, and the gate holds the approval to it: an approval for one
    /// setting is not one for another.
    fn authorize_change(
        &mut self,
        capability: &str,
        initiator: &str,
        subject: &str,
        approval: Option<HumanApproval>,
    ) -> AimResult<Authorization> {
        let mut request = OperationRequest::new(capability, initiator).about(subject);
        if let Some(approval) = approval {
            request = request.approved(approval);
        }
        self.decide(request)
    }

    /// Ask the gate. The decision is recorded whichever way it goes, because
    /// handoff §10 requires an audit trail for refusals as much as approvals.
    ///
    /// What comes back on a yes is the gate's [`Authorization`], and it is what
    /// the adapter asks to see before a request that changes anything is sent.
    fn decide(&mut self, request: OperationRequest) -> AimResult<Authorization> {
        let caps = self.adapter.capabilities();
        let decision = self.gate.authorize(&request, Some(&caps), &self.conditions);
        self.record_decision(&decision.audit);
        decision.into_result()
    }

    /// Wrap a completed operation in the §7 envelope and record its completion.
    fn finish(
        &self,
        tool: &str,
        capability: &str,
        started: Instant,
        outcome: AimResult<Payload>,
    ) -> ToolResult {
        let elapsed = started.elapsed().as_millis() as u64;
        let result = match outcome {
            Ok(p) => {
                let mut r = ToolResult::success(tool, self.session.id.clone(), capability, elapsed)
                    .with_values(p.values);
                if let Some(d) = p.data {
                    r = r.with_data(d);
                }
                if let Some(e) = p.evidence {
                    r = r.with_evidence(e);
                }
                if let Some(m) = p.module {
                    r = r.with_module(m);
                }
                for w in p.warnings {
                    r = r.warn(w);
                }
                r
            }
            Err(e) => {
                let mut r =
                    ToolResult::failure(tool, self.session.id.clone(), capability, elapsed, e);
                // Even a failure gets its evidence pointer: the adapter
                // exchange that failed is often the whole story.
                if let Some(id) = self.recorder.last_response_event() {
                    r = r.with_evidence(id);
                }
                r
            }
        };

        let _ = self.store.append_event(
            &self.session.id,
            EventKind::ToolCompleted {
                tool: tool.to_string(),
                success: result.success,
                execution_time_ms: elapsed,
                warnings: result.warnings.iter().map(|w| w.code.clone()).collect(),
            },
        );
        result
    }

    /// Issue a request and return the messages, tagging each with the evidence
    /// row for the adapter exchange that produced it.
    fn request(
        &mut self,
        request: &ObdRequest,
        target: &RequestTarget,
    ) -> AimResult<Vec<EcuMessage>> {
        self.adapter.request(request, target)
    }

    /// Request from one specific module.
    ///
    /// Prefers physical addressing. When a module's address has no conventional
    /// request counterpart the request goes out functionally and the answer is
    /// filtered by address — which is honest, if slower, and never guesses an
    /// address that might belong to something else.
    fn request_module(
        &mut self,
        module: &Module,
        request: &ObdRequest,
    ) -> AimResult<(EcuMessage, Option<i64>)> {
        // Falls back to a broadcast rather than failing: this path filters the
        // answers by address anyway, so a module whose request address is
        // unknown is still reachable, just less efficiently.
        let target = Self::request_target(module).unwrap_or(RequestTarget::Functional);
        let messages = self.request(request, &target)?;
        let evidence = self.recorder.last_response_event();
        messages
            .into_iter()
            .find(|m| m.address == module.address)
            .map(|m| (m, evidence))
            .ok_or_else(|| {
                AimError::new(
                    ErrorCode::NoData,
                    format!(
                        "module {} did not answer service {:02X}",
                        module.module_key,
                        request.service.id()
                    ),
                )
            })
    }

    /// Ask one module for something the legislation makes every emissions
    /// module report.
    ///
    /// Asked of the module alone first. When that goes unanswered it is asked
    /// the way the legislation defines, of every module at once, and this
    /// module's reply is picked out by its address. A module is only obliged
    /// to answer the second way. The 2023 Odyssey has only ever been asked
    /// for its calibration identifications that way, so whether it answers
    /// when asked alone is not known; a module that does not would otherwise
    /// be reported as "did not answer" for something it gives to anyone who
    /// asks properly.
    fn request_legislated(
        &mut self,
        module: &Module,
        request: &ObdRequest,
    ) -> AimResult<(EcuMessage, Option<i64>)> {
        match self.request_module(module, request) {
            Err(unanswered) if unanswered.code == ErrorCode::NoData => {
                let Ok(messages) = self.request(request, &RequestTarget::Functional) else {
                    return Err(unanswered);
                };
                let evidence = self.recorder.last_response_event();
                messages
                    .into_iter()
                    .find(|m| m.address == module.address)
                    .map(|m| (m, evidence))
                    .ok_or(unanswered)
            }
            other => other,
        }
    }

    /// Peel the response header off a message, surfacing negative responses.
    ///
    /// Returns owned bytes: the parsed [`ObdResponse`] owns its payload, so a
    /// borrow would not outlive this function. Payloads are at most a few
    /// hundred bytes and one copy per exchange is not worth an arena.
    fn payload_of(message: &EcuMessage, request: &ObdRequest) -> AimResult<Vec<u8>> {
        let response = ObdResponse::parse(&message.payload, request.pid.is_some())?;
        response.payload_for(request).map(|p| p.to_vec())
    }

    fn module_by_key(&self, key: &str) -> AimResult<Module> {
        self.store.modules(&self.session.id)?.into_iter().find(|m| m.module_key == key).ok_or_else(
            || {
                AimError::not_found(format!(
                    "no module {key:?} in this session; run scan_modules first"
                ))
            },
        )
    }

    /// A module a discovery pass just heard from, with what this session
    /// already knows about it carried over.
    ///
    /// Discovery learns where a module is — the address it answered on, the
    /// one that reached it, the protocol — and nothing about what it is. It
    /// starts from a placeholder name and an empty identity, and an upsert of
    /// that replaced the name the module had reported about itself: a full scan
    /// turned "SIM ENGINE CONTROL" into "Module at 7E8". Only a read of the
    /// module's own identity gets to change those fields.
    fn keep_what_is_known(&self, found: Module) -> Module {
        let Ok(recorded) = self.module_by_key(&found.module_key) else {
            return found;
        };
        Module {
            name: recorded.name,
            identity: recorded.identity,
            software_version: recorded.software_version,
            // A broadcast outside the legislated block cannot derive a request
            // address, and not knowing one now does not unlearn the one a
            // sweep established earlier.
            request_address: found.request_address.or(recorded.request_address),
            ..found
        }
    }

    /// Take what a module said about itself on an earlier visit, when it is
    /// plainly the same module with the same software.
    ///
    /// One question settles that: its software number, which a dealer's update
    /// changes and a different module would not share. Any other answer, or
    /// none, leaves the record as it was found and the module is read in full.
    fn recall_identity(&mut self, module: &mut Module, target: &RequestTarget, timeout: Duration) {
        if module.identity.uds_identification_read {
            return;
        }
        let recorded = self
            .vehicle
            .as_ref()
            .and_then(|v| self.store.identified_module(&v.id, &module.module_key).ok().flatten());
        let Some(recorded) = recorded else { return };
        // The software number, or whichever of these it has: a Honda module
        // answers only the last.
        // One with no software number at all is still known by its part number.
        const TELLING: [u16; 5] = [0xF188, 0xF195, 0xF181, 0xF113, 0xF111];
        let Some((did, before)) = TELLING.into_iter().find_map(|did| {
            Some((did, recorded.identity.identifiers.get(&format!("{did:04X}"))?.clone()))
        }) else {
            return;
        };
        let request = aim_protocols::UdsRequest::read_data_by_identifier(did).to_bytes();
        let now_says = self
            .adapter
            .request_pdu(&request, target, timeout)
            .ok()
            .and_then(|replies| replies.into_iter().find(|m| m.address == module.address))
            .filter(|m| m.payload.starts_with(&[0x62, (did >> 8) as u8, did as u8]))
            .and_then(|m| aim_protocols::identification_text(&m.payload[3..]));
        if now_says.as_deref() != Some(before.as_str()) {
            return;
        }
        let known = self.identification.entry(module.module_key.clone()).or_default();
        for (did, text) in &recorded.identity.identifiers {
            if let Ok(did) = u16::from_str_radix(did, 16) {
                known.insert(did, text.clone());
            }
        }
        // What this visit has already read of it stays: the emissions side of
        // an engine module is read fresh every time.
        let (ecu_name, calibration_ids, calibration_verification_numbers) = (
            module.identity.ecu_name.take(),
            std::mem::take(&mut module.identity.calibration_ids),
            std::mem::take(&mut module.identity.calibration_verification_numbers),
        );
        module.identity = ModuleIdentity {
            ecu_name,
            calibration_ids,
            calibration_verification_numbers,
            ..recorded.identity
        };
        let placeholder =
            module.name.starts_with("Module at ") || module.name.starts_with("OBD module at ");
        if placeholder {
            module.name = recorded.name;
        }
    }

    /// Read the standard UDS identification identifiers once for a module.
    ///
    /// A module found by address is described by address until it says what it is.
    /// The standard identification identifiers are that statement, read once per module.
    fn read_uds_identification(
        &mut self,
        module: &mut Module,
        target: &RequestTarget,
        timeout: Duration,
    ) {
        // A read that found nothing is asked again: the list below grew after
        // every module on a 2019 F-250 was marked read with nothing to show.
        let knows_something = module.identity.system_name.is_some()
            || module.identity.spare_part_number.is_some()
            || self.identification.get(&module.module_key).is_some_and(|r| !r.is_empty());
        if module.identity.uds_identification_read && knows_something {
            return;
        }

        // The standard identifiers, then the ones Ford modules actually answer.
        // Measured on a 2019 F-250 (2026-09-28): every module refused F197,
        // F187, F18A and F191 (requestOutOfRange), and 32 of 35 answered F188
        // (the standard ECU software number) and F113 and F111, which sit in
        // the manufacturer-specific range and carry Ford part numbers.
        //
        // Then any identifier the vehicle's manufacturer table says its
        // modules report a part number at and is not already asked: F181 on
        // a Honda, where all 13 modules on a 2023 Odyssey refused the rest.
        let decoders = Arc::clone(&self.decoders);
        let maker_table =
            self.vehicle_make().and_then(|make| decoders.module_names.for_make(&make));
        let mut standard_ids = vec![0xF197, 0xF187, 0xF18A, 0xF191, 0xF195, 0xF188, 0xF113, 0xF111];
        for &did in maker_table.map(|t| t.identifiers()).unwrap_or_default() {
            if !standard_ids.contains(&did) {
                standard_ids.push(did);
            }
        }
        let mut answered_once = false;
        let mut kept: Vec<(u16, Vec<u8>)> = Vec::new();

        for &did in &standard_ids {
            let request = aim_protocols::UdsRequest::read_data_by_identifier(did).to_bytes();
            let replies = match self.adapter.request_pdu(&request, target, timeout) {
                Ok(r) => r,
                Err(_) => break, // Stop asking on any error
            };

            let message = replies.into_iter().find(|m| m.address == module.address);
            if let Some(m) = message {
                // Check for positive response: 0x62, then echoed DID, then data
                if m.payload.len() >= 3 && m.payload[0] == 0x62 {
                    let echoed_did = (m.payload[1] as u16) << 8 | (m.payload[2] as u16);
                    if echoed_did == did {
                        kept.push((did, m.payload[3..].to_vec()));
                        answered_once = true;
                        continue;
                    }
                }

                // Check for serviceNotSupported: 0x7F, 0x22, 0x11
                if m.payload.len() >= 3
                    && m.payload[0] == 0x7F
                    && m.payload[1] == 0x22
                    && m.payload[2] == 0x11
                {
                    answered_once = true;
                    break; // Stop asking when serviceNotSupported is received
                }

                // Any other negative response - count as answered and continue
                answered_once = true;
            } else {
                // No message from this module for this DID
                break; // Treat as error and stop asking
            }
        }

        if !answered_once {
            return; // Module never answered, leave everything unchanged
        }

        // Mark that we've read the identification
        module.identity.uds_identification_read = true;

        // Process the collected data
        let uds =
            aim_protocols::UdsIdentity::from_dids(kept.iter().map(|(d, b)| (*d, b.as_slice())));

        // Copy into module identity only if new values are Some
        if let Some(name) = uds.system_name {
            module.identity.system_name = Some(name);
        }
        if let Some(part_number) = uds.spare_part_number {
            module.identity.spare_part_number = Some(part_number);
        }
        if let Some(supplier) = uds.system_supplier {
            module.identity.system_supplier = Some(supplier);
        }
        if let Some(hardware) = uds.hardware_number {
            module.identity.hardware_number = Some(hardware);
        }
        if let Some(software) = uds.software_version {
            module.identity.supplier_software_version = Some(software);
        }

        // Store the text representations for later use
        for (did, bytes) in &kept {
            if let Some(text) = aim_protocols::identification_text(bytes) {
                module.identity.identifiers.insert(format!("{did:04X}"), text.clone());
                self.identification
                    .entry(module.module_key.clone())
                    .or_default()
                    .insert(*did, text);
            }
        }

        let placeholder =
            module.name.starts_with("Module at ") || module.name.starts_with("OBD module at ");

        // Name the module from its system name if it's still using the default name
        if let Some(name) = &module.identity.system_name {
            if placeholder {
                module.name = name.clone();
            }
        } else if let (true, Some(table)) = (placeholder, maker_table) {
            // No system name, which is every module on a Ford and a Honda. Its
            // part number (F113 then F111 on a Ford, F181 on a Honda) says what
            // it is when the base is one this build knows; otherwise it keeps
            // its address.
            let part = table.identifiers().iter().find_map(|did| {
                kept.iter()
                    .find(|(d, _)| d == did)
                    .and_then(|(_, b)| aim_protocols::identification_text(b))
                    .map(|text| (*did, text))
            });
            if let Some((did, part)) = part {
                if let Some(kind) = table.name_for_part(&part) {
                    module.name = kind.to_string();
                    module.identity.system_name = Some(kind.to_string());
                    let module_key = module.module_key.clone();
                    self.learned(
                        &format!("module.{module_key}.identity"),
                        aim_session::FindingOutcome::Observed,
                        format!(
                            "{module_key} reports {} part number {part}, which names it: {kind}.",
                            table.maker()
                        ),
                        format!(
                            "Read from identifier {did:04X} and named by the part-number base in {}.",
                            table.path()
                        ),
                    );
                    return;
                }
            }
        }

        if let Some(name) = module.identity.system_name.clone() {
            let module_key = module.module_key.clone();
            let part_number = module.identity.spare_part_number.clone();
            let supplier = module.identity.system_supplier.clone();
            let hardware = module.identity.hardware_number.clone();
            let software = module.identity.supplier_software_version.clone();
            let mut claim = format!("{module_key} identifies itself as {name}");
            if let Some(part_number) = part_number {
                claim.push_str(&format!(", part {part_number}"));
            }
            if let Some(supplier) = supplier {
                claim.push_str(&format!(", supplier {supplier}"));
            }
            if let Some(hardware) = hardware {
                claim.push_str(&format!(", hardware {hardware}"));
            }
            if let Some(software) = software {
                claim.push_str(&format!(", software {software}"));
            }
            claim.push('.');
            self.learned(
                &format!("module.{module_key}.identity"),
                aim_session::FindingOutcome::Observed,
                claim,
                "Read from the standard UDS identification identifiers (F197, F187, F18A, F191, F195).",
            );
        }
    }

    /// The connected vehicle's make, by its VIN or NHTSA's, when known.
    fn vehicle_make(&self) -> Option<String> {
        self.knowledge_context().make
    }

    /// Where to send this module something.
    ///
    /// [`Module::address`] is where it *answered*, which is not the same place.
    /// Prefers the address discovery actually sent to, falls back to the
    /// standard derivation for the legislated block, and refuses rather than
    /// guessing when neither is available — sending a request to a response
    /// address reaches nothing, and looks exactly like a module that is not
    /// there.
    fn request_target(module: &Module) -> AimResult<RequestTarget> {
        if let Some(addr) = &module.request_address {
            return Ok(RequestTarget::Physical(addr.clone()));
        }
        RequestTarget::from_response_address(&module.address).ok_or_else(|| {
            AimError::new(
                ErrorCode::PreconditionFailed,
                format!(
                    "the address {} listens on is not known. It answered on {}, and outside the \
                     legislated block there is no way to derive one from the other - run a full \
                     scan, which learns both.",
                    module.module_key, module.address
                ),
            )
        })
    }

    /// The primary bus as it actually is: on a pre-CAN vehicle, a K-line or
    /// J1850 wire rather than CAN on pins 6 and 14.
    fn bus_label(&self, bus: VehicleBus) -> String {
        match (bus, legacy_wire(self.adapter.protocol())) {
            (VehicleBus::Primary, Some(wire)) => wire.to_string(),
            _ => bus.label().to_string(),
        }
    }

    /// The primary bus's CAN bit rate, which a pre-CAN bus does not have.
    fn bus_kbits(&self, bus: VehicleBus) -> Option<u32> {
        match (bus, legacy_wire(self.adapter.protocol())) {
            (VehicleBus::Primary, Some(_)) => None,
            (VehicleBus::Primary, None) => bus.kbits(),
            (VehicleBus::Secondary, _) => self.adapter.secondary_bus_kbits(),
        }
    }

    /// Refuse, with the reason, what needs UDS on a vehicle whose diagnostic
    /// bus carries only the legislated OBD-II services.
    ///
    /// Asked anyway, these went to CAN addresses that cannot exist on a K-line
    /// or J1850 wire, and the silence came back as "the address this module
    /// listens on is not known, run a full scan" or "no module answered":
    /// conclusions about the vehicle drawn from asking down the wrong wire.
    fn require_can(&self, what: &str) -> AimResult<()> {
        let protocol = self.adapter.protocol();
        match legacy_wire(protocol) {
            None => Ok(()),
            Some(wire) => Err(AimError::new(
                ErrorCode::CapabilityMissing,
                format!(
                    "{what} uses UDS, which this vehicle does not offer on its diagnostic bus: \
                     it answers on {} over the {wire}, which carries only the legislated OBD-II \
                     services. That says nothing else about the module.",
                    protocol.label()
                ),
            )),
        }
    }

    fn require_usable(&self) -> AimResult<()> {
        if self.adapter.state().is_usable() {
            Ok(())
        } else {
            Err(AimError::new(
                ErrorCode::NoActiveSession,
                format!("adapter is {}", self.adapter.state().name()),
            )
            .with_capabilities(self.adapter.capabilities()))
        }
    }

    // ----------------------------------------------------------- lifecycle

    /// Connect the adapter, record the connection and its capabilities.
    pub fn connect(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("connect", initiator, serde_json::json!({}));
        let outcome =
            self.authorize(capabilities::CONNECT, initiator).and_then(|_| self.connect_inner());
        self.finish("connect", capabilities::CONNECT, t0, outcome)
    }

    fn connect_inner(&mut self) -> AimResult<Payload> {
        self.adapter.connect()?;
        let caps = self.adapter.capabilities();
        let state = self.adapter.state();

        let connection = aim_types::Connection {
            id: ConnectionId::new(),
            session_id: self.session.id.clone(),
            adapter_id: self.adapter.descriptor(),
            transport: caps.transport,
            connected_at: now(),
            disconnected_at: None,
            firmware: caps.firmware.clone(),
            capabilities: caps.clone(),
        };
        self.store.record_connection(&connection)?;
        self.connection_id = Some(connection.id.clone());

        // What we now believe about the vehicle, from evidence only.
        let health = self.adapter.health();
        self.conditions.connection_stable = matches!(state, ConnectionState::Ready);
        self.conditions.ignition_on = matches!(state, ConnectionState::Ready);
        self.conditions.battery_voltage = health.battery_voltage;

        let mut warnings: Vec<Warning> =
            caps.caveats.iter().map(|c| Warning::caution("adapter_caveat", c.clone())).collect();
        let mut prior = None;
        if let ConnectionState::Degraded { reason } = &state {
            warnings.push(Warning::serious("adapter_degraded", reason.clone()));

            // The history was already on disk and nothing looked at it.
            //
            // "The vehicle is not answering" and "the vehicle is not answering
            // *now*, and this same adapter read it twenty minutes ago" send a
            // person to two completely different places. The second is the
            // difference between a dead bus and an intermittent connection,
            // and it was knowable the whole time.
            prior = self
                .store
                .last_successful_contact(
                    &self.adapter.descriptor(),
                    self.vehicle.as_ref().and_then(|v| v.vin.as_deref()),
                )
                .ok()
                .flatten();

            if let Some(p) = &prior {
                // Stated as history and never as reassurance. That it worked
                // before is a fact; that it is fine now is not one, and the
                // wording has to keep those apart.
                let what = if p.same_vehicle {
                    "this same adapter read this same vehicle"
                } else if p.same_adapter {
                    "this same adapter read a vehicle successfully"
                } else {
                    "this vehicle answered a different adapter"
                };
                warnings.push(Warning::info(
                    "answered_before",
                    format!(
                        "Worth knowing: {what} on {}, when {} module(s) replied. That does not \
                         mean anything is working now — it means the problem is more likely to \
                         be intermittent than permanent, which is a different thing to go and \
                         check. Look at the connector and the cable before concluding the bus \
                         is dead.",
                        p.started_at, p.modules
                    ),
                ));
            }
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "connection_id": connection.id,
                "adapter": self.adapter.descriptor(),
                "state": state,
                "protocol": self.adapter.protocol(),
                "protocol_label": self.adapter.protocol().label(),
                "capabilities": caps,
                // Null on a healthy connect, and on the first time anything was
                // ever plugged in.
                "answered_before": prior,
            })),
            warnings,
            ..Default::default()
        })
    }

    /// Disconnect and close the connection record.
    pub fn disconnect(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("disconnect", initiator, serde_json::json!({}));
        let outcome = self.authorize(capabilities::DISCONNECT, initiator).and_then(|_| {
            self.adapter.disconnect()?;
            if let Some(id) = &self.connection_id {
                self.store.close_connection(id)?;
            }
            self.conditions = VehicleConditions::unknown();
            Ok(Payload::with_data(serde_json::json!({
                "state": self.adapter.state(),
            })))
        });
        self.finish("disconnect", capabilities::DISCONNECT, t0, outcome)
    }

    /// End the session. Called once, at shutdown.
    pub fn end_session(&mut self) -> AimResult<()> {
        self.store.end_session(&self.session.id)
    }

    /// Adapter health as a tool result, so the UI polls one shape of thing.
    pub fn adapter_health(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        // Recorded like every other tool. This was the one operation that
        // reached the vehicle without appearing in the log as an invocation,
        // which made it invisible to anything reading the flight recorder to
        // see what the agent had done — and the recorder is meant to be the
        // complete account of a session, not most of one.
        self.record_invocation("adapter_health", initiator, serde_json::json!({}));
        let outcome = self.authorize(capabilities::HEALTH, initiator).map(|_| {
            let health = self.adapter.health();
            let caps = self.adapter.capabilities();
            Payload::with_data(serde_json::json!({
                "health": health,
                "capabilities": caps,
                "descriptor": self.adapter.descriptor(),
                // The counters turned into something a caller can act on.
                // Reporting 345 timeouts is a fact nobody can use; reporting
                // that a silence through this link is ambiguous changes what
                // the next read should be.
                "fitness": aim_types::AdapterFitness::assess(&health, &caps),
            }))
        });
        self.finish("adapter_health", capabilities::HEALTH, t0, outcome)
    }

    // -------------------------------------------------------------- tools

    /// Read the VIN and calibration identifiers, and record the vehicle.
    pub fn identify_vehicle(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("identify_vehicle", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::IDENTIFY_VEHICLE, initiator)
            .and_then(|_| self.identify_vehicle_inner());
        self.finish("identify_vehicle", capabilities::IDENTIFY_VEHICLE, t0, outcome)
    }

    fn identify_vehicle_inner(&mut self) -> AimResult<Payload> {
        self.require_usable()?;
        let request = ObdRequest::vehicle_info(0x02);
        let messages = self.request(&request, &RequestTarget::Functional)?;
        let evidence = self.recorder.last_response_event();

        let message = messages
            .first()
            .ok_or_else(|| AimError::no_data("no module answered the VIN request"))?
            .clone();
        let payload = Self::payload_of(&message, &request)?;
        let observed_at = now();
        let values = self
            .decoders
            .pids
            .decode(0x09, 0x02, &payload, observed_at)?
            .into_iter()
            .map(|mut v| {
                if let Some(e) = evidence {
                    v.provenance = v.provenance.clone().with_evidence_ref(e);
                }
                v
            })
            .collect::<Vec<_>>();

        let vin = values
            .iter()
            .find(|v| v.signal_id == "vin")
            .and_then(|v| v.value.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| {
                AimError::new(
                    ErrorCode::DecoderInputInvalid,
                    "the VIN response did not decode to a VIN",
                )
            })?;

        let mut warnings = Vec::new();
        // The VIN's own check digit is a self-check the standard provides. A
        // failure does not stop identification, but it is never hidden.
        let info = match aim_decoders::decode_vin_info(&vin, self.reference_year) {
            Ok(info) => {
                if !info.check_digit_valid {
                    warnings.push(Warning::serious(
                        "vin_check_digit_invalid",
                        format!("VIN {vin} failed its SAE check-digit test"),
                    ));
                }
                Some(info)
            }
            Err(e) => {
                warnings.push(Warning::serious(
                    "vin_structurally_invalid",
                    format!("VIN {vin:?} is not structurally valid: {}", e.message),
                ));
                None
            }
        };

        // Only fields the VIN standard actually encodes are filled in. Model,
        // trim, engine and transmission stay unknown: this project does not
        // have a licensed VIN-decoding database and will not guess.
        let mut vehicle = Vehicle::from_vin(Some(vin.clone()));
        if let Some(i) = &info {
            vehicle.make = i.manufacturer.clone();
            vehicle.year = i.model_year;
        }
        let vehicle = self.store.upsert_vehicle(&vehicle)?;
        self.store.attach_vehicle(&self.session.id, &vehicle.id)?;
        self.session.vehicle_id = Some(vehicle.id.clone());
        self.vehicle = Some(vehicle.clone());
        let _ = self.store.append_event(
            &self.session.id,
            EventKind::VehicleIdentified {
                vin: Some(vin.clone()),
                vehicle_id: vehicle.id.to_string(),
            },
        );

        // Calibration identifiers come from the same module that gave the VIN.
        let module_address = message.address.clone();
        let mut calibration_ids = Vec::new();
        let mut cvns = Vec::new();
        for (info_type, sink) in [(0x04u8, &mut calibration_ids), (0x06u8, &mut cvns)] {
            let req = ObdRequest::vehicle_info(info_type);
            match self.request(&req, &RequestTarget::Functional) {
                Ok(msgs) => match msgs.iter().find(|m| m.address == module_address) {
                    Some(m) => match Self::payload_of(m, &req)
                        .and_then(|p| self.decoders.pids.decode(0x09, info_type, &p, now()))
                    {
                        Ok(vals) => {
                            for v in vals {
                                if let Value::Text(s) = &v.value {
                                    sink.push(s.trim().to_string());
                                } else if let Value::Raw(s) = &v.value {
                                    sink.push(s.clone());
                                }
                            }
                        }
                        Err(e) => warnings.push(Warning::info(
                            "calibration_decode_failed",
                            format!("service 09 info type {info_type:02X}: {}", e.message),
                        )),
                    },
                    None => warnings.push(Warning::info(
                        "calibration_not_reported",
                        format!("module {module_address} did not answer info type {info_type:02X}"),
                    )),
                },
                Err(e) => {
                    // An incomplete multi-frame reply is the signature of an
                    // adapter mishandling flow control on a long response. It is
                    // harmless here — the CVN is a tamper checksum, not a
                    // diagnostic input — but it is evidence about the adapter,
                    // and a configuration write is exactly the operation that
                    // must not be attempted on a link that drops frames.
                    if e.message.contains("incomplete multi-frame")
                        || e.code == ErrorCode::ProtocolMalformedResponse
                    {
                        self.saw_truncated_response = true;
                    }
                    // Many modules simply do not report every info type. That
                    // is said as itself, not as an adapter transcript.
                    let why = if e.code == ErrorCode::NoData {
                        String::from("not reported by this vehicle")
                    } else {
                        e.message
                    };
                    warnings.push(Warning::info(
                        "calibration_unavailable",
                        format!("service 09 info type {info_type:02X}: {why}"),
                    ))
                }
            }
        }

        // Said once, when the vehicle is known, rather than discovered one
        // refused write at a time.
        let gateway = self.gateway();
        if let Some(g) = &gateway {
            warnings.push(Warning::info(
                "security_gateway_listed",
                format!(
                    "This vehicle is listed as having a {} (from model year {}). Reading is not \
                     affected; changing configuration is expected to be refused. {}",
                    g.name, g.from_model_year, g.allows
                ),
            ));
        }

        Ok(Payload {
            values,
            data: Some(serde_json::json!({
                "vin": vin,
                "vehicle_id": vehicle.id,
                "vin_decoded": info,
                "reported_by": module_address,
                "calibration_ids": calibration_ids,
                "calibration_verification_numbers": cvns,
                "security_gateway": gateway,
            })),
            warnings,
            evidence,
            module: Some(module_address),
        })
    }

    /// Discover which modules answer, and name them from what they report.
    pub fn scan_modules(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("scan_modules", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::SCAN_MODULES, initiator)
            .and_then(|_| self.scan_modules_inner());
        self.finish("scan_modules", capabilities::SCAN_MODULES, t0, outcome)
    }

    /// Discover the modules on the primary bus only.
    ///
    /// The first step of a checkup, which goes on to ask every computer on
    /// every bus itself. Sweeping the second bus here as well would do the
    /// slowest part of that twice.
    pub fn scan_primary_modules(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("scan_modules", initiator, serde_json::json!({ "bus": "primary" }));
        let outcome = self
            .authorize(capabilities::SCAN_MODULES, initiator)
            .and_then(|_| self.scan_modules_on(true));
        self.finish("scan_modules", capabilities::SCAN_MODULES, t0, outcome)
    }

    /// Discover modules on every bus this adapter can reach.
    ///
    /// Most of a vehicle is not on the legislated high-speed bus. Body, comfort
    /// and instrument modules — the ones that own nearly everything
    /// configurable — commonly sit on a slower body bus, and an adapter that
    /// only ever asks the fast one sees the powertrain and calls it the
    /// vehicle.
    ///
    /// Each bus is reported separately, including the ones where nothing
    /// answered. That distinction is load-bearing: an adapter can accept every
    /// bit-rate command and still not be wired to the pins the second bus uses,
    /// and nothing on the wire can tell the two apart. So silence is recorded
    /// as silence, never as "this vehicle has no second bus".
    fn scan_modules_inner(&mut self) -> AimResult<Payload> {
        self.scan_modules_on(false)
    }

    fn scan_modules_on(&mut self, only_this_bus: bool) -> AimResult<Payload> {
        self.require_usable()?;

        let home = self.adapter.current_bus();
        let mut buses = vec![home];
        if !only_this_bus && self.adapter.capabilities().multiple_can_buses {
            for bus in [VehicleBus::Primary, VehicleBus::Secondary] {
                if bus != home {
                    buses.push(bus);
                }
            }
        }

        let mut all: Vec<Module> = Vec::new();
        let mut reports: Vec<serde_json::Value> = Vec::new();
        let mut evidence = None;
        let mut fatal: Option<AimError> = None;

        for bus in buses {
            if self.adapter.current_bus() != bus {
                if let Err(e) = self.adapter.select_bus(bus) {
                    reports.push(serde_json::json!({
                        "bus": bus,
                        "label": self.bus_label(bus),
                        "reached": false,
                        "modules": 0,
                        "note": format!("the adapter would not switch to this bus: {e}"),
                    }));
                    continue;
                }
            }

            // Not `?`. An error here still has to leave the adapter on the bus
            // it was found on, or a failed scan would silently redirect every
            // request made afterwards.
            let found = match self.scan_one_bus(bus) {
                Ok(found) => found,
                Err(e) => {
                    fatal = Some(e);
                    break;
                }
            };
            if evidence.is_none() {
                evidence = self.recorder.last_response_event();
            }
            reports.push(serde_json::json!({
                "bus": bus,
                "label": self.bus_label(bus),
                "reached": true,
                "modules": found.len(),
                // What the bus actually runs at, where that had to be found
                // out. The primary bus states its own; the secondary one is
                // whatever answered, and recording it is how the next scan of
                // this vehicle skips the search. A pre-CAN bus has no CAN rate.
                "kbits": self.bus_kbits(bus),
                "note": if found.is_empty() {
                    // Deliberately not a conclusion about the vehicle.
                    Some(format!(
                        "nothing answered on the {}. That can mean the vehicle has no modules \
                         there, or that this adapter's connector is not wired to the pins that \
                         bus uses — the two are indistinguishable from here.",
                        self.bus_label(bus)
                    ))
                } else {
                    None
                },
            }));
            all.extend(found);
        }

        // Back where we started, whatever happened. Everything after a scan
        // assumes the bus it was already talking to, and leaving the adapter
        // pointed somewhere else would make the next unrelated request fail in
        // a way nobody would connect to having run a scan.
        if self.adapter.current_bus() != home {
            if let Err(e) = self.adapter.select_bus(home) {
                tracing::warn!(error = %e, "cannot return to the original bus after a scan");
            }
        }

        if let Some(e) = fatal {
            return Err(e);
        }

        if all.is_empty() {
            return Err(AimError::no_data("no module answered the discovery request"));
        }

        // What this scan taught, kept past the session.
        //
        // The rate especially: it is searched for by trying bit rates until one
        // carries traffic, and rediscovering it on every connect costs a second
        // and a half of probing for an answer this vehicle already gave.
        let secondary = all.iter().filter(|m| m.module_key.starts_with("BUS2_")).count();
        if secondary > 0 {
            if let Some(kbits) = self.adapter.secondary_bus_kbits() {
                self.learned(
                    "bus.secondary.rate",
                    aim_session::FindingOutcome::Observed,
                    format!("The second CAN bus, on pins 3 and 11, runs at {kbits} kbit/s."),
                    "Found by trying each candidate rate and listening for traffic.",
                );
            }
            self.learned(
                "bus.secondary.modules",
                aim_session::FindingOutcome::Observed,
                format!(
                    "{secondary} modules answer on the secondary bus and {} on the primary.",
                    all.len() - secondary
                ),
                "Counted by a module scan: the legislated broadcast plus the addresses already \
                 known on the primary bus, and a TesterPresent address sweep on the secondary.",
            );
        }

        self.learned(
            "bus.primary.protocol",
            aim_session::FindingOutcome::Observed,
            format!("The primary bus answers on {}.", self.adapter.protocol().label()),
            "The protocol the adapter settled on when a module scan reached the vehicle.",
        );

        Ok(Payload {
            data: Some(serde_json::json!({
                "modules": all,
                "buses": reports,
                "protocol": self.adapter.protocol(),
                "protocol_label": self.adapter.protocol().label(),
            })),
            evidence,
            ..Default::default()
        })
    }

    /// The discovery sweep on whichever bus the adapter is currently on.
    /// Something that answered, and what it was asked.
    ///
    /// The two discovery strategies know different things. A broadcast learns
    /// only the address a module replied *from* and has to derive the request
    /// address by convention; a sweep already knows what it asked, because it
    /// chose it. Keeping both means neither has to pretend.
    fn discover_by_broadcast(&mut self) -> AimResult<Vec<Responder>> {
        // Service 01 PID 00 is the one request every OBD-II module must answer,
        // which makes it the discovery probe on the bus where that obligation
        // exists.
        let request = ObdRequest::current_data(0x00);
        let messages = match self.request(&request, &RequestTarget::Functional) {
            Ok(m) => m,
            // A bus nobody answers on is a finding, not a failure. The caller
            // records it as silence and carries on to the next one.
            Err(e) if e.code == ErrorCode::NoData => Vec::new(),
            Err(e) => return Err(e),
        };

        Ok(messages
            .iter()
            .map(|message| Responder {
                address: message.address.clone(),
                // Derivable here, and only here: this came from a functional
                // broadcast, and the legislated block is the one place response
                // and request addresses are related by the standard.
                request_address: RequestTarget::from_response_address(&message.address).and_then(
                    |t| match t {
                        RequestTarget::Physical(a) => Some(a),
                        RequestTarget::Functional => None,
                    },
                ),
            })
            .collect())
    }

    /// Ask every diagnostic address in turn whether anybody is home.
    ///
    /// Slower than a broadcast and the only thing that works where modules have
    /// no obligation to answer one. A negative response counts: a module that
    /// refuses the request has told us it exists, which is the question being
    /// asked. Measured on a 2019 F-250, three of twenty-nine modules answered
    /// `7F 3E 12` — subfunction not supported — and treating that as silence
    /// would have lost them.
    /// Every (request, response) address pair this vehicle has already answered
    /// on, for one bus.
    ///
    /// Evidence rather than a range. A module is listed here because it was
    /// discovered and recorded, and the request address is the one a scan
    /// actually sent to — outside the legislated block there is no formula
    /// relating the two, so a pair that has been observed is the only kind
    /// worth having.
    ///
    /// Nothing is concluded from a module being absent here: a vehicle that has
    /// never been scanned has none, and that says nothing about the vehicle.
    ///
    /// Scoped to the vehicle, not the session. Scoping it to the session made
    /// this empty on every fresh connect — which is the one moment it has to
    /// work, because that is when somebody presses the button and waits.
    fn known_addresses_on(&self, bus: VehicleBus) -> Vec<(String, String)> {
        let recorded = match self.vehicle.as_ref() {
            Some(v) => self.store.modules_for_vehicle(&v.id).unwrap_or_default(),
            // No VIN read yet. The session's own list is all there is, and on a
            // fresh connect that is correctly empty.
            None => self.store.modules(&self.session.id).unwrap_or_default(),
        };
        recorded
            .into_iter()
            .filter(|m| VehicleBus::of_module_key(&m.module_key) == bus)
            .filter_map(|m| match Self::request_target(&m) {
                Ok(RequestTarget::Physical(request)) => Some((request, m.address)),
                _ => None,
            })
            .collect()
    }

    fn discover_by_address_sweep(&mut self) -> AimResult<Vec<Responder>> {
        let probe = aim_protocols::UdsRequest::tester_present(false).to_bytes();
        let (budget, _) = self.calibrate_probe_budget();
        let mut found = Vec::new();
        let mut uncarried = 0usize;

        for address in scan_addresses(self.adapter.protocol()) {
            let target = RequestTarget::Physical(address.clone());
            let replies = match self.adapter.probe_pdu(&probe, &target, budget) {
                Ok(replies) => replies,
                // The bus is not carrying requests at all, so the rest of the
                // range would be told the same. See the constant.
                Err(e) if bus_did_not_carry(&e) => {
                    uncarried += 1;
                    if uncarried >= UNCARRIED_BEFORE_A_SWEEP_STOPS {
                        tracing::info!(
                            stopped_at = %address,
                            found = found.len(),
                            "the bus is not carrying requests; the address sweep stops here"
                        );
                        break;
                    }
                    continue;
                }
                // Nobody there, or the bus said nothing. Either way this
                // address is not a module and the sweep moves on.
                Err(_) => continue,
            };
            uncarried = 0;
            for reply in replies {
                found.push(Responder {
                    address: reply.address.clone(),
                    // Known rather than derived: this is the address the
                    // request was sent to.
                    request_address: Some(address.clone()),
                });
            }
        }

        Ok(found)
    }

    fn scan_one_bus(&mut self, bus: VehicleBus) -> AimResult<Vec<Module>> {
        // Which question to ask depends on which bus is being asked.
        //
        // The legislated broadcast is the right probe on the primary bus and
        // finds nothing at all on the secondary one. Measured on a 2019 F-250
        // on 2026-09-11: with the second bus confirmed alive — 239 frames in
        // five seconds — `7DF 0100`, `3E00` and `0902` every one returned NO
        // DATA, while a TesterPresent sweep of the same bus found 29 modules.
        //
        // Body modules are not emissions modules. They have no obligation to
        // answer service 01 and they do not. A sweep that asked them anyway
        // would have reported an empty bus and been believed.
        let mut responders = match bus {
            VehicleBus::Primary => self.discover_by_broadcast()?,
            VehicleBus::Secondary => self.discover_by_address_sweep()?,
        };

        // The broadcast is not the whole primary bus.
        //
        // Service 01 reaches the modules that are obliged to answer it, and on
        // a gateway vehicle that is not the same set as the modules reachable
        // on those wires. Measured on a 2019 F-250: the body controller answers
        // on the primary bus at 72E, because the gateway forwards it there —
        // and it answers nothing the broadcast asks, because it is not an
        // emissions module.
        //
        // The effect was that a rescan reported two modules where a full scan
        // had reported thirty-one. The stored list survives — modules are
        // upserted, never deleted — so this is not lost data; it is a scan
        // whose *answer* contradicts the database behind it, and the answer is
        // what the screen renders and what the assistant is handed. The body
        // controller a configuration write needs disappeared from view every
        // time somebody pressed Rescan, quietly, because two modules is a
        // plausible answer for a truck.
        //
        // Asking every address would fix it and turn a two-second rescan into a
        // minute. So this asks only the addresses this vehicle has already been
        // seen to answer on — evidence, not a range — which is cheap because
        // they answer, and complete for every module already known. Finding a
        // module nobody has ever seen is what the full scan is for, and it says
        // so on its own screen.
        if bus == VehicleBus::Primary {
            let already: std::collections::BTreeSet<String> =
                responders.iter().map(|r| r.address.clone()).collect();
            for (request_addr, response_addr) in self.known_addresses_on(bus) {
                if already.contains(&response_addr) {
                    continue;
                }
                let target = RequestTarget::Physical(request_addr.clone());
                let budget = self.adapter.capabilities().discovery_budget().read;
                let probe = aim_protocols::UdsRequest::tester_present(false).to_bytes();
                let answered = match self.adapter.request_pdu(&probe, &target, budget) {
                    Ok(replies) => replies.iter().any(|m| m.address == response_addr),
                    Err(_) => false,
                };
                if answered {
                    responders.push(Responder {
                        address: response_addr,
                        request_address: Some(request_addr),
                    });
                }
            }
        }

        let protocol = self.adapter.protocol();

        let mut discovered = Vec::new();
        for responder in &responders {
            // The bus is part of the identity, not a label on it. Two buses can
            // both have a module at 7E8, and a key that ignored which bus it
            // came from would quietly overwrite one with the other.
            let key = match bus {
                VehicleBus::Primary => format!("ECU_{}", responder.address),
                other => format!("{}_{}", other.key_prefix(), responder.address),
            };
            let module = self.keep_what_is_known(Module {
                id: aim_types::ModuleId::new(),
                session_id: self.session.id.clone(),
                module_key: key.clone(),
                request_address: responder.request_address.clone(),
                // Named by address until the module tells us otherwise. Which
                // module sits at which address is vehicle-specific, and
                // guessing would be an invention.
                name: format!("OBD module at {}", responder.address),
                address: responder.address.clone(),
                protocol,
                identity: ModuleIdentity::default(),
                software_version: None,
                discovered_at: now(),
            });
            let stored = self.store.upsert_module(&module)?;
            let _ = self.store.append_event(
                &self.session.id,
                EventKind::ModuleDiscovered {
                    module_key: key.clone(),
                    address: responder.address.clone(),
                },
            );
            discovered.push(stored);
        }

        // Ask each module for its own name. A module that answers gets named
        // by evidence; one that does not keeps its address-based label.
        let mut named = Vec::new();
        for module in discovered {
            let mut module = module;
            if let Ok(name) = self.read_ecu_name(&module) {
                module.name = name;
                module = self.store.upsert_module(&module)?;
            }
            named.push(module);
        }

        Ok(named)
    }

    fn read_ecu_name(&mut self, module: &Module) -> AimResult<String> {
        let request = ObdRequest::vehicle_info(0x0A);
        let (message, _) = self.request_module(module, &request)?;
        let payload = Self::payload_of(&message, &request)?;
        let values = self.decoders.pids.decode(0x09, 0x0A, &payload, now())?;
        values
            .into_iter()
            .find_map(|v| v.value.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AimError::no_data("module reported an empty ECU name"))
    }

    /// Read everything a module will say about the software it runs.
    ///
    /// Reads only. The requests are OBD-II service 09 (name, calibration
    /// identification, calibration verification number) and UDS service 0x22
    /// for the standard identification identifiers, in whatever session the
    /// module is already in. No session is opened, no security access is
    /// asked for, and nothing is written, reset or programmed.
    ///
    /// Every identifier comes back with the flight-recorder row it was read
    /// from and the bytes themselves. Every identifier asked for and not
    /// given comes back too, with the refusal: "the module would not say" is
    /// a fact about the vehicle, and an identifier nobody made up.
    pub fn read_calibration_identity(&mut self, module_key: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_calibration_identity",
            initiator,
            serde_json::json!({ "module": module_key }),
        );
        let outcome = self
            .authorize(capabilities::MODULE_IDENTITY, initiator)
            .and_then(|_| self.software_identity(module_key))
            .map(|(identity, warnings)| Payload {
                data: Some(serde_json::json!({
                    "availability": identity.availability(),
                    "identity": identity,
                })),
                warnings,
                evidence: self.recorder.last_response_event(),
                module: Some(module_key.to_string()),
                ..Default::default()
            });
        self.finish("read_calibration_identity", capabilities::MODULE_IDENTITY, t0, outcome)
    }

    /// Read what a module says about its software, then look through the
    /// calibration files on this computer for one that is that software.
    ///
    /// The first half is [`DiagnosticService::read_calibration_identity`] and
    /// sends the same reads. The second half is
    /// [`aim_calibration::Library::find`], the same search the screen and the
    /// HTTP route run, and it touches neither the vehicle nor a network.
    ///
    /// The caller names a module and nothing else. It cannot supply the
    /// identity to match against, a path, or an address: what is matched is
    /// what the module itself just said.
    pub fn find_calibration(&mut self, module_key: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "find_calibration",
            initiator,
            serde_json::json!({ "module": module_key }),
        );
        let outcome = self
            .authorize(capabilities::MODULE_IDENTITY, initiator)
            .and_then(|_| match self.calibration_library.clone() {
                Some(library) => Ok(library),
                None => Err(AimError::bad_request(
                    "this build has no folder for calibration files, so there is nowhere to look",
                )),
            })
            .and_then(|library| {
                let (identity, mut warnings) = self.software_identity(module_key)?;
                let found = library.find(&identity, &now().to_rfc3339());
                let resolution = &found.resolution;
                if resolution.incomplete {
                    warnings.push(Warning::caution(
                        "calibration_search_incomplete",
                        "A place calibration files are kept could not be searched, so a file                          may be there that was not looked at. The sources list says which.",
                    ));
                }
                // Said on every search, whatever it found: nothing below
                // establishes who made a file.
                let limits = serde_json::json!({
                    "manufacturer_origin": "NOT_ESTABLISHED",
                    "why": "Nothing in this app checks a manufacturer's signature. A match says \
                            which calibration a file is described as or names, never who made it.",
                    "software_inside_files": "PAYLOAD_OPAQUE",
                    "downloads": false,
                    "writes_to_vehicle": false,
                });
                Ok(Payload {
                    data: Some(serde_json::json!({
                        "availability": identity.availability(),
                        "identity": identity,
                        "search": found,
                        "limits": limits,
                    })),
                    warnings,
                    evidence: self.recorder.last_response_event(),
                    module: Some(module_key.to_string()),
                    ..Default::default()
                })
            });
        self.finish("find_calibration", capabilities::MODULE_IDENTITY, t0, outcome)
    }

    /// What is established about the vehicle itself, for an identity.
    ///
    /// Only what is settled: a field two sources disagree about is left out,
    /// because a calibration must not be matched against a guess.
    fn vehicle_facts_into(&self, id: &mut aim_calibration::CalibrationIdentity) {
        use aim_calibration::{Field, Identified, IdentitySource};
        let vehicle = self.identity();
        let source_of = |evidence: &[crate::identity::Evidence]| {
            if evidence.iter().any(|e| e.source != crate::identity::EvidenceSource::Vpic) {
                IdentitySource::VinStructure
            } else {
                IdentitySource::Lookup { name: String::from("NHTSA vPIC") }
            }
        };
        for (name, field) in [
            ("vin", Field::Vin),
            ("make", Field::Make),
            ("model", Field::Model),
            ("model_year", Field::ModelYear),
        ] {
            let Some(found) = vehicle.fields.iter().find(|f| f.field == name) else { continue };
            if let [only] = found.candidates.as_slice() {
                id.record(
                    field,
                    Identified {
                        value: only.value.clone(),
                        source: source_of(&only.evidence),
                        evidence_ref: None,
                        raw_hex: None,
                    },
                );
            }
        }
        for observed in &vehicle.observations {
            if observed.about == "engine"
                && observed.source == crate::identity::EvidenceSource::Vpic
            {
                id.record(
                    Field::Engine,
                    Identified {
                        value: observed.value.clone(),
                        source: IdentitySource::Lookup { name: String::from("NHTSA vPIC") },
                        evidence_ref: None,
                        raw_hex: None,
                    },
                );
            }
        }
    }

    /// The read itself: the identity, and anything the caller should be told
    /// about it. Sends only reads.
    fn software_identity(
        &mut self,
        module_key: &str,
    ) -> AimResult<(aim_calibration::CalibrationIdentity, Vec<Warning>)> {
        use aim_calibration::{
            CalibrationIdentity, Field, Identified, IdentitySource, NotGiven, Unanswered,
        };

        self.require_usable()?;
        let mut module = self.module_by_key(module_key)?;
        let mut id = CalibrationIdentity::for_module(&module.module_key, &module.address);
        id.protocol = Some(self.adapter.protocol().label().to_string());
        self.vehicle_facts_into(&mut id);

        // ---- the legislated identification, service 09 ----------------------
        for (info_type, field) in [
            (0x0Au8, Field::ModuleName),
            (0x04, Field::CalibrationId),
            (0x06, Field::CalibrationVerificationNumber),
        ] {
            let source = IdentitySource::ObdInfoType { info_type };
            let request = ObdRequest::vehicle_info(info_type);
            match self.request_legislated(&module, &request) {
                Ok((message, evidence)) => {
                    let raw = hex_of(&message.payload);
                    let decoded = Self::payload_of(&message, &request)
                        .and_then(|p| self.decoders.pids.decode(0x09, info_type, &p, now()));
                    match decoded {
                        Ok(values) => {
                            let before = id.values(field).len();
                            for v in values {
                                let text = match &v.value {
                                    Value::Text(s) => s.trim().to_string(),
                                    Value::Raw(s) => s.clone(),
                                    _ => continue,
                                };
                                id.record(
                                    field,
                                    Identified {
                                        value: text,
                                        source: source.clone(),
                                        evidence_ref: evidence,
                                        raw_hex: Some(raw.clone()),
                                    },
                                );
                            }
                            if id.values(field).len() == before {
                                id.unanswered.push(Unanswered {
                                    field: Some(field),
                                    source,
                                    state: NotGiven::Empty,
                                    reason: String::from("the module answered with nothing in it"),
                                    evidence_ref: evidence,
                                    raw_hex: Some(raw),
                                });
                            }
                        }
                        // Kept whole. A reply that cannot be read is not
                        // turned into a value, and a refusal is not passed
                        // off as a reply that could not be read.
                        Err(e) => {
                            let (state, reason) =
                                refusal_of(&message.payload).unwrap_or_else(|| {
                                    (
                                        NotGiven::Unreadable,
                                        format!("the reply could not be read: {}", e.message),
                                    )
                                });
                            id.unanswered.push(Unanswered {
                                field: Some(field),
                                source,
                                state,
                                reason,
                                evidence_ref: evidence,
                                raw_hex: Some(raw),
                            })
                        }
                    }
                }
                Err(e) => id.unanswered.push(Unanswered {
                    field: Some(field),
                    source,
                    // A refusal is the module speaking. Anything else that
                    // went wrong on the way is a reading that failed, and is
                    // not passed off as the module having nothing to say.
                    state: match e.code {
                        ErrorCode::NoData => NotGiven::NoAnswer,
                        ErrorCode::NegativeResponse => NotGiven::Refused,
                        _ => NotGiven::Unreadable,
                    },
                    reason: if e.code == ErrorCode::NoData {
                        String::from("the module did not answer")
                    } else {
                        e.message.clone()
                    },
                    evidence_ref: self.recorder.last_response_event(),
                    raw_hex: None,
                }),
            }
        }

        // ---- the standard identification identifiers, service 0x22 ----------
        if let Ok(target) = Self::request_target(&module) {
            let home = match &target {
                RequestTarget::Physical(a) => self.reach_module(a),
                RequestTarget::Functional => None,
            };
            // Why the rest were not asked, once there is a reason not to.
            let mut not_asking: Option<&'static str> = None;
            for (did, field) in SOFTWARE_IDENTITY_DIDS {
                let source = IdentitySource::UdsDid { did };
                if let Some(why) = not_asking {
                    id.unanswered.push(Unanswered {
                        field: Some(field),
                        source,
                        state: NotGiven::NotAsked,
                        reason: format!("not asked: {why}"),
                        evidence_ref: None,
                        raw_hex: None,
                    });
                    continue;
                }
                let request = aim_protocols::UdsRequest::read_data_by_identifier(did).to_bytes();
                let replies = self.adapter.request_pdu(&request, &target, IDENTITY_READ);
                let evidence = self.recorder.last_response_event();
                let reply =
                    replies.ok().and_then(|r| r.into_iter().find(|m| m.address == module.address));
                let Some(reply) = reply else {
                    id.unanswered.push(Unanswered {
                        field: Some(field),
                        source,
                        state: NotGiven::NoAnswer,
                        reason: String::from("the module did not answer"),
                        evidence_ref: evidence,
                        raw_hex: None,
                    });
                    not_asking = Some("the module did not answer the identifier before it");
                    continue;
                };
                let raw = hex_of(&reply.payload);
                let p = &reply.payload;
                let (state, reason) =
                    if p.len() >= 3 && p[0] == 0x62 && u16::from_be_bytes([p[1], p[2]]) == did {
                        match aim_protocols::identification_text(&p[3..]) {
                            Some(text) => {
                                id.record(
                                    field,
                                    Identified {
                                        value: text,
                                        source: source.clone(),
                                        evidence_ref: evidence,
                                        raw_hex: Some(raw.clone()),
                                    },
                                );
                                continue;
                            }
                            None => (
                                NotGiven::Unreadable,
                                String::from("the module answered with bytes that are not text"),
                            ),
                        }
                    } else if let Some(refusal) = refusal_of(p).filter(|_| p[1] == 0x22) {
                        if p[2] == 0x11 {
                            not_asking = Some("the module does not support reading identifiers");
                        }
                        refusal
                    } else {
                        (
                            NotGiven::Unreadable,
                            String::from(
                                "the module answered with something other than the identifier",
                            ),
                        )
                    };
                id.unanswered.push(Unanswered {
                    field: Some(field),
                    source,
                    state,
                    reason,
                    evidence_ref: evidence,
                    raw_hex: Some(raw),
                });
            }
            self.restore_bus(home);
        }

        // ---- kept against the module and the vehicle ------------------------
        // The calibration identification was read at identification time and
        // then kept nowhere a module's record could show it. Measured on a
        // 2023 Honda Odyssey (2026-10-04): both modules reported one, and both
        // were stored with an empty list.
        let calibrations: Vec<String> =
            id.values(Field::CalibrationId).into_iter().map(String::from).collect();
        let cvns: Vec<String> =
            id.values(Field::CalibrationVerificationNumber).into_iter().map(String::from).collect();
        if !calibrations.is_empty() {
            module.identity.calibration_ids = calibrations.clone();
        }
        if !cvns.is_empty() {
            module.identity.calibration_verification_numbers = cvns.clone();
        }
        if let Some(found) = id.fields.get(&Field::ModuleName).and_then(|v| {
            v.iter().find(|i| i.source == IdentitySource::ObdInfoType { info_type: 0x0A })
        }) {
            module.identity.ecu_name = Some(found.value.clone());
        }
        self.store.upsert_module(&module)?;

        if !calibrations.is_empty() {
            let checksum = if cvns.is_empty() {
                String::new()
            } else {
                format!(", verification number {}", cvns.join(", "))
            };
            self.learned(
                &format!("module.{module_key}.calibration"),
                aim_session::FindingOutcome::Observed,
                format!("{module_key} reports calibration {}{checksum}.", calibrations.join(", ")),
                "Read from OBD-II service 09, information types 04 and 06.",
            );
        }

        let mut warnings = Vec::new();
        if !id.names_its_software() {
            warnings.push(Warning::info(
                "software_identity_not_reported",
                "This module did not report anything that identifies its software: no \
                 calibration identification, and none of the standard identification \
                 identifiers. That is common outside the engine and transmission, and it means \
                 no calibration file can be matched to it.",
            ));
        }

        Ok((id, warnings))
    }

    /// Read a module's identity: ECU name, calibration ids, CVNs.
    pub fn get_module_identity(&mut self, module_key: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "get_module_identity",
            initiator,
            serde_json::json!({ "module": module_key }),
        );
        let outcome = self
            .authorize(capabilities::MODULE_IDENTITY, initiator)
            .and_then(|_| self.module_identity_inner(module_key));
        self.finish("get_module_identity", capabilities::MODULE_IDENTITY, t0, outcome)
    }

    fn module_identity_inner(&mut self, module_key: &str) -> AimResult<Payload> {
        self.require_usable()?;
        let mut module = self.module_by_key(module_key)?;
        let mut warnings = Vec::new();
        let mut identity = ModuleIdentity::default();

        for (info_type, label) in [(0x0Au8, "ecu_name"), (0x04, "calibration_id"), (0x06, "cvn")] {
            let request = ObdRequest::vehicle_info(info_type);
            let decoded = self
                .request_module(&module, &request)
                .and_then(|(m, _)| Self::payload_of(&m, &request))
                .and_then(|p| self.decoders.pids.decode(0x09, info_type, &p, now()));
            match decoded {
                Ok(values) => {
                    for v in values {
                        match (&v.value, info_type) {
                            (Value::Text(s), 0x0A) => identity.ecu_name = Some(s.trim().into()),
                            (Value::Text(s), 0x04) => {
                                identity.calibration_ids.push(s.trim().into())
                            }
                            (Value::Raw(s), 0x06) | (Value::Text(s), 0x06) => {
                                identity.calibration_verification_numbers.push(s.clone())
                            }
                            _ => {}
                        }
                    }
                }
                Err(e) => warnings.push(Warning::info(
                    "identity_field_unavailable",
                    if e.code == ErrorCode::NoData {
                        format!("{label}: not reported by this module")
                    } else {
                        format!("{label}: {}", e.message)
                    },
                )),
            }
        }

        if let Some(name) = &identity.ecu_name {
            if !name.is_empty() {
                module.name = name.clone();
            }
        }
        // Only what service 09 answered is replaced. The rest of the identity
        // came from the scan's UDS read, and replacing it wholesale wiped it:
        // measured on a 2019 F-250 (2026-09-28), opening a second-bus module,
        // which never answers service 09, reset it to "never identified".
        if identity.ecu_name.is_some() {
            module.identity.ecu_name = identity.ecu_name.clone();
        }
        if !identity.calibration_ids.is_empty() {
            module.identity.calibration_ids = identity.calibration_ids.clone();
        }
        if !identity.calibration_verification_numbers.is_empty() {
            module.identity.calibration_verification_numbers =
                identity.calibration_verification_numbers.clone();
        }
        let identity = module.identity.clone();
        let module = self.store.upsert_module(&module)?;

        Ok(Payload {
            data: Some(serde_json::json!({ "module": module, "identity": identity })),
            warnings,
            evidence: self.recorder.last_response_event(),
            module: Some(module_key.to_string()),
            ..Default::default()
        })
    }

    /// Enumerate the service 01 PIDs a module supports.
    pub fn read_supported_pids(&mut self, module_key: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_supported_pids",
            initiator,
            serde_json::json!({ "module": module_key }),
        );
        let outcome = self
            .authorize(capabilities::READ_SUPPORTED_PIDS, initiator)
            .and_then(|_| self.supported_pids_inner(module_key));
        self.finish("read_supported_pids", capabilities::READ_SUPPORTED_PIDS, t0, outcome)
    }

    fn supported_pids_inner(&mut self, module_key: &str) -> AimResult<Payload> {
        self.require_usable()?;
        let module = self.module_by_key(module_key)?;
        let pids = self.enumerate_supported(&module)?;

        // Report which of the supported PIDs this build can actually decode.
        // A PID the vehicle offers and the decoders do not know is a gap worth
        // showing rather than hiding.
        let described: Vec<serde_json::Value> = pids
            .iter()
            .map(|pid| match self.decoders.pids.get(0x01, *pid) {
                Some(c) => serde_json::json!({
                    "pid": pid,
                    "hex": format!("{pid:02X}"),
                    "signal_id": c.def.signal_id,
                    "name": c.def.name,
                    "unit": c.def.unit,
                    // A dashboard needs to know a gauge from a bitmask. Without
                    // this the UI drew "PIDs supported: 01,04,05,0B,0C,0D,0F,10"
                    // in 22px monospace and it overflowed its card.
                    "kind": c.def.kind,
                    "is_measurement": matches!(
                        c.def.kind,
                        aim_decoders::PidKind::Numeric | aim_decoders::PidKind::Enum
                    ),
                    "verification": c.def.verification,
                    "decoder_available": true,
                    // The older signal this carries the same reading as, so a
                    // dashboard that opens on coolant temperature opens on it
                    // on an engine that has it only here.
                    "stands_in_for": c.def.stands_in_for,
                }),
                None => serde_json::json!({
                    "pid": pid,
                    "hex": format!("{pid:02X}"),
                    "decoder_available": false,
                }),
            })
            .collect();
        let undecodable = described.iter().filter(|d| d["decoder_available"] == false).count();

        let mut warnings = Vec::new();
        if undecodable > 0 {
            warnings.push(Warning::info(
                "pids_without_decoders",
                format!("{undecodable} supported PIDs have no decoder definition in this build"),
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "module": module_key,
                "count": pids.len(),
                "pids": described,
            })),
            warnings,
            evidence: self.recorder.last_response_event(),
            module: Some(module_key.to_string()),
            ..Default::default()
        })
    }

    /// Each self-test result with roughly where its subject is and what kind
    /// of part it tests, for the monitors the standard gives to one.
    fn placed_monitors(&self, readings: &[aim_decoders::MonitorReading]) -> Vec<serde_json::Value> {
        readings
            .iter()
            .map(|reading| {
                let mut entry = serde_json::to_value(reading).unwrap_or_default();
                let placed = self.decoders.parts.place_monitor(reading.mid);
                if let Some(fields) = entry.as_object_mut() {
                    fields.insert("region".into(), serde_json::json!(placed.region));
                    fields.insert("part".into(), serde_json::json!(placed.part));
                }
                entry
            })
            .collect()
    }

    /// Read service 06 on-board monitor test results.
    ///
    /// This is the reading a code reader cannot give you. A DTC says a monitor
    /// has already failed; service 06 gives the monitor's *measured value next
    /// to the limit it is judged by*, so a catalyst at 0.58 against a 0.60 limit
    /// shows up as passing-and-nearly-gone months before it sets P0420.
    ///
    /// Every result carries `passed` and `margin`, which are exact regardless of
    /// scaling: the value and both limits arrive in the same unit whatever that
    /// unit is. The scaled numbers are supporting evidence and marked as
    /// unverified, because this build's UAS table has not been checked against a
    /// real vehicle.
    pub fn read_monitor_tests(&mut self, module_key: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_monitor_tests",
            initiator,
            serde_json::json!({ "module": module_key }),
        );
        let outcome = self
            .authorize(capabilities::READ_MONITOR_TESTS, initiator)
            .and_then(|_| self.monitor_tests_inner(module_key));
        self.finish("read_monitor_tests", capabilities::READ_MONITOR_TESTS, t0, outcome)
    }

    fn monitor_tests_inner(&mut self, module_key: &str) -> AimResult<Payload> {
        self.require_usable()?;
        let module = self.module_by_key(module_key)?;

        // Before CAN, service 06 is a different message: test and component
        // IDs with manufacturer-defined limits, where CAN has monitor IDs and
        // standard scalings. Parsed as the CAN form it would produce test
        // names, values and pass/fail verdicts that look right and mean
        // nothing, so it is not asked at all.
        let protocol = self.adapter.protocol();
        if legacy_wire(protocol).is_some() {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "module": module_key,
                    "supported": false,
                    "layout_not_decoded": true,
                    "monitors": [],
                })),
                warnings: vec![Warning::info(
                    "monitor_tests_pre_can_layout",
                    format!(
                        "This vehicle answers on {}. Before CAN, self-test results come in a \
                         different layout, with limits each manufacturer defines, which this \
                         build does not decode. Rather than show those numbers under the wrong \
                         meaning, it shows none.",
                        protocol.label()
                    ),
                )],
                module: Some(module_key.to_string()),
                ..Default::default()
            });
        }

        let mids = self.enumerate_supported_mids(&module)?;
        let mut warnings = Vec::new();
        if mids.is_empty() {
            // Plenty of vehicles answer service 06 with nothing useful, and a
            // few do not implement it at all. That is a fact about the vehicle,
            // not a failure of the scan.
            warnings.push(Warning::info(
                "no_monitor_tests",
                "this module reports no service 06 monitors; many vehicles \
                 built before roughly 2005 do not implement it",
            ));
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "module": module_key,
                    "supported": false,
                    "monitors": [],
                })),
                warnings,
                evidence: self.recorder.last_response_event(),
                module: Some(module_key.to_string()),
                ..Default::default()
            });
        }

        let mut readings = Vec::new();
        let mut unanswered = Vec::new();
        let mut truncated = 0usize;
        let mut bus_errors = 0usize;
        let mut abandoned: Option<u8> = None;

        for mid in &mids {
            // Stop after repeated bus errors rather than grinding through the
            // rest of the list.
            //
            // Measured on a real truck: a `CAN ERROR` reply leaves the link
            // unhappy for a moment, and continuing to hammer it made the *next*
            // unrelated reads fail too — so a monitor sweep could knock out the
            // live data the user was actually looking at. Backing off keeps the
            // damage to the sweep that caused it.
            if bus_errors >= 2 {
                abandoned = Some(*mid);
                break;
            }
            let request = ObdRequest::monitor_results(*mid);
            let message = match self.request_module(&module, &request) {
                Ok((m, _)) => m,
                // A MID listed in the mask that then refuses to answer is worth
                // naming rather than dropping: it is usually a monitor that has
                // not run yet this drive cycle.
                Err(e) => {
                    if matches!(e.code, ErrorCode::AdapterError | ErrorCode::VehicleNotResponding) {
                        bus_errors += 1;
                    }
                    unanswered.push(format!("{mid:02X}"));
                    continue;
                }
            };
            let payload = match Self::payload_of(&message, &request) {
                Ok(p) => p,
                Err(_) => {
                    unanswered.push(format!("{mid:02X}"));
                    continue;
                }
            };
            let (tests, leftover) = decode_monitor_response(*mid, &payload);
            truncated += leftover;
            readings.extend(self.decoders.monitors.interpret_all(&tests));
        }

        if !unanswered.is_empty() {
            warnings.push(Warning::info(
                "monitors_did_not_answer",
                format!(
                    "{} of {} supported monitors returned no result (usually a \
                     monitor that has not run yet this drive cycle): {}",
                    unanswered.len(),
                    mids.len(),
                    unanswered.join(", ")
                ),
            ));
        }
        if truncated > 0 {
            warnings.push(Warning::caution(
                "monitor_reply_truncated",
                format!("{truncated} trailing bytes did not form a whole test record"),
            ));
        }
        if let Some(stopped_at) = abandoned {
            warnings.push(Warning::caution(
                "monitor_sweep_abandoned",
                format!(
                    "the bus reported errors, so the sweep stopped at monitor {stopped_at:02X} \
                     rather than continuing. Results above are complete; the rest were not asked \
                     for. Re-check with the engine running and the adapter seated."
                ),
            ));
        }
        if readings.iter().any(|r| r.unknown_scaling) {
            warnings.push(Warning::info(
                "monitor_scaling_unknown",
                "some results use a scaling this build does not have; their \
                 pass or fail verdict is still exact, but the numbers are shown \
                 as raw counts",
            ));
        }

        let failing = readings.iter().filter(|r| !r.passed).count();
        // Under a tenth of the limit band left is the interesting case: still
        // passing, so no code, but not for much longer.
        const MARGINAL: f64 = 0.10;
        let marginal =
            readings.iter().filter(|r| r.passed && r.margin.is_some_and(|m| m < MARGINAL)).count();

        Ok(Payload {
            data: Some(serde_json::json!({
                "module": module_key,
                "supported": true,
                "monitors": self.placed_monitors(&readings),
                "failing": failing,
                "marginal": marginal,
                "marginal_threshold": MARGINAL,
                "scaling_verification": "unverified",
            })),
            warnings,
            evidence: self.recorder.last_response_event(),
            module: Some(module_key.to_string()),
            ..Default::default()
        })
    }

    /// Ask which monitor ids a module supports, walking the mask chain.
    ///
    /// Service 06 mirrors service 01 here: MID 0x00 returns a four-byte mask
    /// covering 0x01–0x20, and bit 0x20 means "ask again at 0x20". Only the
    /// masks the module actually acknowledges are followed.
    fn enumerate_supported_mids(&mut self, module: &Module) -> AimResult<Vec<u8>> {
        // Cached for the session, exactly as the service 01 mask chain is.
        //
        // Measured on a real truck: without this, one visit to the Inspect
        // screen re-walked the whole chain every time the card mounted, and a
        // session that opened the screen four times put ninety service 06
        // requests on the bus. Which monitors a module has does not change
        // while the key is on.
        if let Some(cached) = self.supported_mids.get(&module.module_key) {
            return Ok(cached.clone());
        }
        let mut found: BTreeSet<u8> = BTreeSet::new();
        let mut base: u8 = 0x00;
        loop {
            let request = ObdRequest::monitor_results(base);
            let message = match self.request_module(module, &request) {
                Ok((m, _)) => m,
                // Unlike service 01, a module refusing MID 0x00 is not an
                // error: service 06 is optional in practice and the caller is
                // told it is unsupported.
                Err(_) => break,
            };
            let payload = match Self::payload_of(&message, &request) {
                Ok(p) => p,
                Err(_) => break,
            };
            let mids = match decode_supported_pids(base, &payload) {
                Ok(m) => m,
                Err(_) => break,
            };
            found.extend(mids.iter().copied());

            let next = base.wrapping_add(0x20);
            if next > base && mids.contains(&next) {
                base = next;
            } else {
                break;
            }
        }
        // 0x00 and the continuation markers are questions, not monitors.
        let list: Vec<u8> = found.into_iter().filter(|m| *m != 0x00 && m % 0x20 != 0).collect();
        self.supported_mids.insert(module.module_key.clone(), list.clone());
        Ok(list)
    }

    /// List the configurable features that could apply to this vehicle.
    ///
    /// "Could apply" is doing real work here. A VIN prefix and a model-year
    /// range narrow the list; they do not establish that a particular truck was
    /// built with the hardware. Only reading the vehicle's own configuration
    /// does that, and this build cannot, so every entry says how far it can go.
    pub fn list_features(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("list_features", initiator, serde_json::json!({}));
        let outcome =
            self.authorize(capabilities::LIST_FEATURES, initiator).map(|_| self.features_inner());
        self.finish("list_features", capabilities::LIST_FEATURES, t0, outcome)
    }

    fn features_inner(&mut self) -> Payload {
        let context = self.knowledge_context();
        let vin = context.vin.clone();

        // Asked through the knowledge interface, which is what brings
        // candidates into this list at all. A mapping measured on a
        // near-identical truck used to be invisible here — scoped to one VIN
        // and therefore matching nobody else — and the next owner of the same
        // truck got a list of things nobody had ever measured.
        let answers = self.decoders.features.mappings(&context);
        let candidates =
            answers.iter().filter(|k| k.authority == Authority::MeasuredOnSimilarVehicle).count();

        let features: Vec<serde_json::Value> = answers
            .iter()
            .map(|k| {
                let f = k.answer.feature;
                serde_json::json!({
                    "id": f.id,
                    "name": f.name,
                    "easy": f.easy,
                    "technical": f.technical,
                    "risk": f.risk,
                    "risk_label": f.risk.label(),
                    "modules": f.modules,
                    "requires": f.requires,
                    "support": f.support(),
                    "verification": f.verification,
                    "source": f.source,
                    "notes": f.notes,
                    "writable_in_principle": f.writable_in_principle(),
                    // Where this claim came from and how much it has to do with
                    // the vehicle in front of us. A candidate is readable and
                    // never writable, and the interface has to be able to say
                    // which of the two it is looking at.
                    "authority": k.authority.as_str(),
                    "authority_explanation": k.authority.explain(),
                    "measured_on_this_vehicle": k.authority.is_about_this_vehicle(),
                    // What FORScan community notes the owner keeps say about
                    // the same setting. Shown beside the definition and never
                    // merged into it: a note is a claim, read-only, and not
                    // ours to pass on (#51).
                    "community_notes": self
                        .decoders
                        .forscan
                        .about(f, &context)
                        .into_iter()
                        .map(|(n, authority)| serde_json::json!({
                            "name": n.definition.name,
                            "technical": n.definition.technical,
                            "source": n.definition.source,
                            "authority": authority.as_str(),
                            "licence": aim_decoders::forscan::FORSCAN.licence.as_str(),
                        }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect();

        let mut warnings = Vec::new();
        if vin.is_none() {
            warnings.push(Warning::info(
                "vehicle_not_identified",
                "No VIN has been read this session, so this list is not narrowed \
                 to your vehicle. Identify the vehicle for a shorter, more \
                 relevant list.",
            ));
        }
        // An empty list on an identified vehicle is the catalogue having
        // nothing for it, which is not the vehicle having no settings. Said,
        // so an empty screen is not read as a finding about the vehicle.
        if vin.is_some() && features.is_empty() {
            let vehicle = context.make.as_deref().unwrap_or("this vehicle");
            warnings.push(Warning::info(
                "no_features_for_this_vehicle",
                format!(
                    "None of the {} settings this build knows about is recorded for {vehicle}. \
                     That is a gap in the catalogue, not a finding about the vehicle: its \
                     modules may well have settings, at addresses nobody has recorded here yet.",
                    self.decoders.features.len()
                ),
            ));
        }
        if candidates > 0 {
            warnings.push(Warning::caution(
                "mappings_from_a_similar_vehicle",
                format!(
                    "{candidates} of these were measured on a DIFFERENT vehicle that closely \
                     resembles yours. {} Reading one costs nothing and is how it stops being a \
                     guess.",
                    Authority::MeasuredOnSimilarVehicle.explain()
                ),
            ));
        }
        Payload {
            data: Some(serde_json::json!({
                "features": features,
                "catalog_size": self.decoders.features.len(),
                "narrowed_to_vehicle": vin.is_some(),
                "from_a_similar_vehicle": candidates,
            })),
            warnings,
            ..Default::default()
        }
    }

    // ----------------------------------------------------------- procedures

    /// Check where the vehicle is against what a procedure needs.
    ///
    /// Read-only, and called repeatedly while somebody works towards the
    /// state. Each call reads the signals the conditions depend on and reports
    /// what still has to change — the vehicle is asked, never the person. "I'm
    /// holding 2500" is a claim; engine speed is a reading.
    ///
    /// A procedure that cannot be run safely by one person is refused here
    /// rather than part-way through, so nobody is led into starting it.
    pub fn check_procedure(&mut self, procedure_id: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "check_procedure",
            initiator,
            serde_json::json!({ "procedure": procedure_id }),
        );
        let outcome = self
            .authorize(capabilities::READ_LIVE_DATA, initiator)
            .and_then(|_| self.check_procedure_inner(procedure_id));
        self.finish("check_procedure", capabilities::READ_LIVE_DATA, t0, outcome)
    }

    fn check_procedure_inner(&mut self, procedure_id: &str) -> AimResult<Payload> {
        let Some(procedure) = crate::procedure::Procedure::by_id(procedure_id) else {
            return Err(AimError::not_found(format!(
                "no procedure {procedure_id:?}. `list_procedures` shows the ones this build has."
            )));
        };

        // Refused before it begins, not after. A procedure needing road speed
        // is described so somebody knows what it would take, and never walked
        // through — that would mean reading a screen while driving.
        if !procedure.safe_for_one_person() {
            let why = procedure.why_not_alone().unwrap_or_default();
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "procedure": procedure.id,
                    "name": procedure.name,
                    "state": crate::procedure::ProcedureState::Refused,
                    "refused_because": why,
                    "purpose": procedure.purpose,
                })),
                warnings: vec![Warning::serious("procedure_needs_two_people", why)],
                ..Default::default()
            });
        }

        self.require_usable()?;
        let module = self.procedure_module();
        if let Some(does_not_apply) = self.procedure_does_not_apply(&procedure, &module) {
            return Ok(does_not_apply);
        }
        let fuel = self.fuel_type(&module);
        let engine = fuel.as_deref().and_then(crate::procedure::Engine::from_fuel_type);

        // Which readings this engine has decides which signal a condition is
        // read from, so its list is asked for before the conditions are.
        self.learn_supported_pids(&module);

        let mut checks = Vec::new();
        let mut warnings = Vec::new();
        for condition in &procedure.conditions {
            // The signal this engine carries the reading on, which is not
            // always the one the condition names.
            let consulted = condition.signal().map(|s| self.signal_on_module(&module, s));
            let (value, unmeasurable) = match &consulted {
                Some(signal) => match self.sample_signal(&module, signal) {
                    Ok((v, verification)) => {
                        if condition.signal() != Some(signal.as_str()) {
                            warnings.push(self.stand_in_note(
                                &module,
                                condition.signal().unwrap_or_default(),
                                signal,
                                verification,
                            ));
                        }
                        (Some(v), None)
                    }
                    Err(e) => (None, Some(e.message)),
                },
                None => (
                    None,
                    Some(String::from(
                        "This vehicle cannot report this, so it would have to be taken on your \
                         word. It is recorded as stated rather than measured.",
                    )),
                ),
            };
            checks.push(crate::procedure::ConditionCheck {
                condition: condition.clone(),
                instruction: condition.instruction(),
                signal: consulted,
                value,
                // Unreadable is not satisfied. A condition nobody could check
                // must not count as met, or the window would close on a state
                // that was never established.
                met: value.is_some_and(|v| condition.satisfied_by(v)),
                unmeasurable,
            });
        }

        let all_met = !checks.is_empty() && checks.iter().all(|c| c.met);
        let blocking = checks.iter().find(|c| !c.met);
        let next_step = match (&blocking, all_met) {
            (Some(c), _) => c.instruction.clone(),
            (None, true) => format!(
                "Hold it there for {} seconds while the readings are taken.",
                procedure.hold_seconds
            ),
            (None, false) => String::from("Nothing to check."),
        };

        Ok(Payload {
            data: Some(serde_json::json!({
                "procedure": procedure.id,
                "name": procedure.name,
                "purpose": procedure.purpose,
                "state": if all_met {
                    crate::procedure::ProcedureState::Holding
                } else {
                    crate::procedure::ProcedureState::Waiting
                },
                "conditions": checks,
                "all_met": all_met,
                "next_step": next_step,
                "hold_seconds": procedure.hold_seconds,
                "safety_notes": procedure.safety_notes,
                "measures": procedure.measure,
                "fuel_type": fuel,
                "engine": engine,
                "not_on_this_engine": engine.map(|e| procedure.not_on(e)).unwrap_or_default(),
            })),
            warnings,
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    /// Read the signals a procedure measures, having confirmed its conditions.
    ///
    /// The conditions are re-checked immediately before and immediately after
    /// the readings, and the result says so. A measurement taken while the
    /// state was drifting is not a measurement under that state, and the
    /// difference is the whole reason a procedure exists rather than a plain
    /// read.
    pub fn run_procedure(&mut self, procedure_id: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "run_procedure",
            initiator,
            serde_json::json!({ "procedure": procedure_id }),
        );
        let outcome = self
            .authorize(capabilities::READ_LIVE_DATA, initiator)
            .and_then(|_| self.run_procedure_inner(procedure_id));
        self.finish("run_procedure", capabilities::READ_LIVE_DATA, t0, outcome)
    }

    fn run_procedure_inner(&mut self, procedure_id: &str) -> AimResult<Payload> {
        let Some(procedure) = crate::procedure::Procedure::by_id(procedure_id) else {
            return Err(AimError::not_found(format!("no procedure {procedure_id:?}")));
        };
        if !procedure.safe_for_one_person() {
            return Err(AimError::new(
                ErrorCode::OperationNotAllowed,
                procedure.why_not_alone().unwrap_or_default(),
            ));
        }
        self.require_usable()?;

        if let Some(does_not_apply) =
            self.procedure_does_not_apply(&procedure, &self.procedure_module())
        {
            return Ok(does_not_apply);
        }
        let before = self.check_procedure_inner(procedure_id)?;
        let held_before =
            before.data.as_ref().and_then(|d| d["all_met"].as_bool()).unwrap_or(false);
        if !held_before {
            return Ok(Payload {
                data: before.data,
                warnings: vec![Warning::caution(
                    "conditions_not_met",
                    "The vehicle is not in the state this procedure needs, so nothing was \
                     measured. What is still required is in the conditions above.",
                )],
                ..Default::default()
            });
        }

        // The readings, taken while the state holds.
        let module = self.procedure_module();
        let reading = self.read_live_data(&module, &procedure.measure, "user:procedure");

        // And again afterwards. If the state broke while this was happening,
        // the readings describe a vehicle that was on its way somewhere else.
        let after = self.check_procedure_inner(procedure_id)?;
        let held_after = after.data.as_ref().and_then(|d| d["all_met"].as_bool()).unwrap_or(false);

        // What was asked for against what came back.
        //
        // A procedure exists to establish something, and it says which signals
        // establish it. Reading some of them and reporting success is how
        // `warm_idle` — whose whole purpose is fuel trims at operating
        // temperature — ran on a warm engine on a real truck, measured no fuel
        // trims, and reported success. Two separate reasons a signal can be
        // missing, and neither is visible in a list of the values that did
        // arrive: the id might not exist, or this engine might not have it. A
        // diesel has no fuel trims to report.
        //
        // What this engine cannot produce at all is not missing: a diesel
        // holding 2500 rpm is measured on what it has, and the fuel trims it
        // has none of are named separately rather than failing the run.
        let fuel = self.fuel_type(&module);
        let engine = fuel.as_deref().and_then(crate::procedure::Engine::from_fuel_type);
        let not_on_this_engine = engine.map(|e| procedure.not_on(e)).unwrap_or_default();
        // A reading taken from the PID this engine carries it on was taken.
        let read_instead = reading.data.as_ref().map(|d| d["read_instead"].clone());
        let read_as = |wanted: &String| -> String {
            read_instead
                .as_ref()
                .and_then(|map| map[wanted.as_str()].as_str())
                .map_or_else(|| wanted.clone(), String::from)
        };
        let missing: Vec<String> = procedure
            .measure
            .iter()
            .filter(|wanted| !not_on_this_engine.contains(wanted))
            .filter(|wanted| {
                let read_as = read_as(wanted);
                !reading.values.iter().any(|v| v.signal_id == read_as)
            })
            .cloned()
            .collect();

        let mut warnings = reading.warnings.clone();
        if let (Some(engine), false) = (engine, not_on_this_engine.is_empty()) {
            warnings.push(Warning::info(
                "not_on_this_engine",
                format!(
                    "{} not measured: this engine reports that it is {}, which does not produce \
                     {}. That is a fact about the engine, not a fault, and the measurement is \
                     complete without {}.",
                    not_on_this_engine.join(", "),
                    engine.describe(),
                    if not_on_this_engine.len() == 1 { "it" } else { "them" },
                    if not_on_this_engine.len() == 1 { "it" } else { "them" },
                ),
            ));
        }
        if !missing.is_empty() {
            // What the engine structurally lacks has already been taken out
            // above; what is left is something it might have and did not send.
            let because = match fuel.as_deref() {
                Some(fuel) => format!(" This engine reports its fuel type as {fuel}."),
                None => String::new(),
            };
            warnings.push(Warning::caution(
                "declared_measurements_missing",
                format!(
                    "This procedure exists to measure {}, and {} did not read on this vehicle. \
                     What is below is what answered, not the measurement the procedure \
                     describes.{because} A signal that an engine cannot produce is a fact about \
                     the vehicle rather than a fault.",
                    procedure.measure.join(", "),
                    missing.join(", ")
                ),
            ));
        }

        if !held_after {
            warnings.push(Warning::caution(
                "conditions_broke_during_the_reading",
                "The vehicle left the required state while these were being read, so they were \
                 not all taken under it. Treat them as ordinary live data rather than as a \
                 measurement under load, and run it again.",
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "procedure": procedure.id,
                "name": procedure.name,
                "state": if held_after {
                    crate::procedure::ProcedureState::Measured
                } else {
                    crate::procedure::ProcedureState::Lost
                },
                // Both ends, because the claim being made is about the whole
                // window rather than about either instant.
                "conditions_before": before.data.as_ref().map(|d| d["conditions"].clone()),
                "conditions_after": after.data.as_ref().map(|d| d["conditions"].clone()),
                "held_throughout": held_after,
                "purpose": procedure.purpose,
                // Both lists, always. "Complete" is the honest headline: the
                // conditions can hold perfectly while the thing being
                // established never gets read.
                "fuel_type": fuel,
                "engine": engine,
                "declared": procedure.measure,
                "not_on_this_engine": not_on_this_engine,
                "unavailable": missing,
                "complete": missing.is_empty() && held_after,
            })),
            values: reading.values.clone(),
            warnings,
            evidence: reading.raw_evidence_ref,
            ..Default::default()
        })
    }

    /// The security gateway this vehicle is listed as having, if any.
    ///
    /// From the identified make and model year against
    /// `vehicle-profiles/gateways/gateways.yaml`. A listing, not a measurement.
    /// Every candidate for each is asked, so a make contested between the
    /// manufacturer the VIN names and the brand vPIC names is still listed.
    fn gateway(&self) -> Option<aim_decoders::gateways::Gateway> {
        let identity = self.identity();
        let years: Vec<Option<u16>> = match identity.candidates("model_year") {
            years if years.is_empty() => vec![None],
            years => years.iter().map(|y| y.parse().ok()).collect(),
        };
        identity.candidates("make").into_iter().find_map(|make| {
            years.iter().find_map(|year| self.decoders.gateways.for_vehicle(make, *year).cloned())
        })
    }

    /// What this engine burns, according to the engine.
    ///
    /// Service 01 PID 0x51, which this build has decoded since before it could
    /// read a second bus and which nothing ever asked for. `None` when the
    /// module does not report it, which many do not — that is an absence of
    /// information, not an engine with no fuel.
    ///
    /// Worth asking because whole classes of measurement do not exist on some
    /// engines. Fuel trims are the example that caught this project out: they
    /// are a correction around a petrol engine's stoichiometric target, a
    /// diesel does not run to one, and a procedure built around them reported
    /// success on a diesel having measured none of them.
    ///
    /// Asked once per module per session, and the answer kept either way: a
    /// procedure check is polled while somebody works towards a state, and a
    /// module that does not report its fuel will not start between polls.
    fn fuel_type(&mut self, module_key: &str) -> Option<String> {
        if let Some(known) = self.fuel_types.get(module_key) {
            return known.clone();
        }
        let result = self.read_pid(module_key, "fuel_type", "user:procedure");
        let fuel = result
            .success
            .then(|| {
                result.values.first().and_then(|v| match &v.value {
                    aim_types::Value::Text(t) => Some(t.clone()),
                    _ => None,
                })
            })
            .flatten();
        self.fuel_types.insert(module_key.to_string(), fuel.clone());
        fuel
    }

    /// The engine module a procedure reads.
    ///
    /// The module known to report engine speed, when one is; otherwise the
    /// engine's legislated address in whichever addressing the vehicle uses,
    /// `7E8` or `18DAF110`; otherwise any module answering in the emissions
    /// block. This looked for `7E8` alone, and on a 29-bit vehicle every
    /// procedure waited forever on a module that was not there.
    fn procedure_module(&self) -> String {
        let modules = self.store.modules(&self.session.id).unwrap_or_default();
        let reports_rpm =
            |key: &str| self.supported_pids.get(key).is_some_and(|pids| pids.contains(&0x0C));
        let emissions_block = |address: &str| {
            let a = address.to_ascii_uppercase();
            (a.len() == 3 && ("7E8"..="7EF").contains(&a.as_str()))
                || (a.len() == 8 && a.starts_with("18DAF1"))
        };
        modules
            .iter()
            .find(|m| reports_rpm(&m.module_key))
            .or_else(|| {
                modules.iter().find(|m| {
                    m.address.eq_ignore_ascii_case("7E8")
                        || m.address.eq_ignore_ascii_case("18DAF110")
                })
            })
            .or_else(|| modules.iter().find(|m| emissions_block(&m.address)))
            .map(|m| m.module_key.clone())
            .unwrap_or_else(|| String::from("ECU_7E8"))
    }

    /// The answer for a procedure that means nothing on this engine, or `None`
    /// when it applies or the engine does not say.
    ///
    /// Before anybody is asked to do anything. Asked of the engine, not of the
    /// make. An engine that does not say is given the procedure, and the run
    /// reports whatever it could not read.
    fn procedure_does_not_apply(
        &mut self,
        procedure: &crate::procedure::Procedure,
        module: &str,
    ) -> Option<Payload> {
        let fuel = self.fuel_type(module);
        let engine = fuel.as_deref().and_then(crate::procedure::Engine::from_fuel_type);
        let why = engine.and_then(|e| procedure.why_not_on(e))?;
        Some(Payload {
            data: Some(serde_json::json!({
                "procedure": procedure.id,
                "name": procedure.name,
                "purpose": procedure.purpose,
                "state": crate::procedure::ProcedureState::DoesNotApply,
                "does_not_apply_because": why,
                "fuel_type": fuel,
                "engine": engine,
                "applies_to": procedure.engines,
                "all_met": false,
            })),
            warnings: vec![Warning::info("procedure_does_not_apply", why)],
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    /// One signal's current value, as a number, and how far its decoding has
    /// been checked.
    fn sample_signal(
        &mut self,
        module_key: &str,
        signal: &str,
    ) -> AimResult<(f64, aim_types::VerificationStatus)> {
        let result = self.read_pid(module_key, signal, "user:procedure");
        if !result.success {
            return Err(result
                .error
                .clone()
                .unwrap_or_else(|| AimError::new(ErrorCode::NoData, "no reading")));
        }
        // By id where the reply names it, not by position: a reply can carry
        // a second sensor, and can carry that one alone.
        let by_id = result.values.iter().find(|v| v.signal_id == signal);
        let named = self.decoders.pids.address_of(signal).is_some();
        by_id
            .or_else(|| result.values.first().filter(|_| !named))
            .and_then(|v| match &v.value {
                aim_types::Value::Number(n) => Some((*n, v.provenance.verification)),
                aim_types::Value::Integer(n) => Some((*n as f64, v.provenance.verification)),
                _ => None,
            })
            .ok_or_else(|| {
                AimError::new(ErrorCode::NoData, format!("{signal} did not decode to a number"))
            })
    }

    /// Ask a module which PIDs it has, if that is not known yet.
    ///
    /// Kept for the session, so this costs its handful of requests once. A
    /// module that does not answer is left unknown, is asked for each signal
    /// by the name it was asked for, and is not asked for its list again
    /// here: this runs ahead of every live sample.
    fn learn_supported_pids(&mut self, module_key: &str) {
        if self.supported_pids.contains_key(module_key)
            || !self.pid_list_asked.insert(module_key.to_string())
        {
            return;
        }
        if let Ok(module) = self.module_by_key(module_key) {
            let _ = self.enumerate_supported(&module);
        }
    }

    /// The signal to ask `module_key` for when `signal` is wanted.
    ///
    /// Usually `signal` itself. A module that lists its PIDs, does not list
    /// this one, and does list a PID carrying the same reading is asked for
    /// that instead: a 2023 Honda Odyssey has no PID 05, and its coolant
    /// temperature is on 67 alone. Asked for by its older name, that engine
    /// had no coolant temperature at all, and a procedure waiting on a warm
    /// engine waited for ever.
    ///
    /// Decided from what the module says it has, never by trying one and then
    /// the other. A module whose list is not known is asked for `signal`.
    fn signal_on_module(&self, module_key: &str, signal: &str) -> String {
        let Some((0x01, pid)) = self.decoders.pids.address_of(signal) else {
            return signal.to_string();
        };
        let Some(supported) = self.supported_pids.get(module_key) else {
            return signal.to_string();
        };
        if supported.contains(&pid) {
            return signal.to_string();
        }
        self.decoders
            .pids
            .stand_ins_for(signal)
            .into_iter()
            .find(|c| supported.contains(&c.def.pid))
            .map_or_else(|| signal.to_string(), |c| c.def.signal_id.clone())
    }

    /// What to say when a reading came from the PID a module carries it on
    /// rather than the one it was asked for by.
    fn stand_in_note(
        &self,
        module_key: &str,
        wanted: &str,
        read: &str,
        verification: aim_types::VerificationStatus,
    ) -> Warning {
        let pid = |signal: &str| {
            self.decoders
                .pids
                .address_of(signal)
                .map_or_else(String::new, |(_, pid)| format!(" (PID {pid:02X})"))
        };
        let unchecked = if verification == aim_types::VerificationStatus::Verified {
            ""
        } else {
            " This build's decoding of it has not yet been checked against a vehicle."
        };
        Warning::info(
            "signal_read_from_another_pid",
            format!(
                "{module_key} does not list {wanted}{}. {read}{} carries the same reading and \
                 was read instead.{unchecked}",
                pid(wanted),
                pid(read),
            ),
        )
    }
}

// ------------------------------------------------------------- as-built

/// The makes whose as-built files come in Ford's format.
///
/// Ford's own marques, and Mazda. Measured 2026-12-11 on a 2016 Mazda3
/// (BM): its as-built file is the same XML, with lines labelled like
/// `726-01-01` and a checksum byte closing each line, and the modules it names
/// (720, 726, 731, 737, 7B7) all answered on the bus and gave the same
/// Ford-style part-number reads (F111, F113, F188). Treating any other
/// manufacturer's identifiers as Ford blocks would make live values unsafe to
/// interpret.
///
/// What is *not* measured on a Mazda is the block-to-identifier
/// correspondence (block N ↔ `0xDE00 + (N - 1)`). See
/// [`as_built_layout_measured`].
///
/// The make reaching here is whatever decoding the VIN's world manufacturer
/// identifier produced, and that is a description of the manufacturer rather
/// than a brand: a real F-250 settles as `"Ford Motor Company (US, truck)"`.
/// Compared with `makes_match` for that reason - the same whole-word
/// comparison the signal catalogue already uses - because an equality test
/// reads a Ford as somebody else's vehicle and refuses the very file that was
/// issued for it.
fn make_has_as_built(make: &str) -> bool {
    ["Ford", "Lincoln", "Mercury", "Mazda"]
        .iter()
        .any(|marque| aim_decoders::catalog::makes_match(marque, make))
}

/// Whether block N ↔ `0xDE00 + (N - 1)` has been measured on this make.
///
/// Only on Ford's marques, where a block holding the VIN matched the live read
/// of its identifier byte for byte. On a Mazda the file is accepted as a
/// factory record, but anything that reads it through that correspondence is
/// unconfirmed until a live comparison shows the blocks line up.
fn as_built_layout_measured(make: &str) -> bool {
    ["Ford", "Lincoln", "Mercury"]
        .iter()
        .any(|marque| aim_decoders::catalog::makes_match(marque, make))
}

/// Said wherever a Mazda's file is held or imported.
const AS_BUILT_LAYOUT_UNMEASURED: &str =
    "On this make the file's format is confirmed but its block numbering has not been checked \
     against the modules yet. Block N is read as data identifier 0xDE00 + (N - 1), which is \
     measured on Ford only. Run \"compare to factory\" while connected: if the blocks match the \
     live reads, the numbering holds on this car too; if every block differs, it does not, and \
     the differences are not changes.";

/// Where the manufacturer publishes the file, when that is known.
///
/// Ford's, for a Ford and for a vehicle whose make is not known yet (the
/// behaviour before makes were told apart). None for a Mazda: this project
/// does not know of a public download page for it, and will not invent one.
fn as_built_download_page(make: Option<&str>) -> Option<&'static str> {
    const MOTORCRAFT: &str = "https://www.motorcraftservice.com/AsBuilt";
    match make {
        None => Some(MOTORCRAFT),
        Some(m) if as_built_layout_measured(m) => Some(MOTORCRAFT),
        Some(_) => None,
    }
}

/// What a silent second bus means on a make whose second network is not
/// where the search looks, when that is known.
///
/// The search tries CAN on pins 3 and 11, which is where Ford, Mazda and Volvo
/// put it. Many General Motors vehicles carry theirs on single-wire CAN at pin
/// 1 instead, which this build does not try, so silence there is the expected
/// answer rather than a finding about the vehicle.
fn second_bus_note_for_make(make: &str) -> Option<&'static str> {
    ["General Motors", "Chevrolet", "GMC", "Buick", "Cadillac"]
        .iter()
        .any(|marque| aim_decoders::catalog::makes_match(marque, make))
        .then_some(
            " Many General Motors vehicles carry their second network on single-wire CAN at \
             pin 1, which this build does not try, so on this vehicle silence here is expected \
             and says nothing about what is on it.",
        )
}

/// Refuse a known non-Ford vehicle before import, while leaving an
/// unidentified vehicle to the existing per-VIN validation rather than
/// inventing a refusal.
fn as_built_unsupported_reason(make: Option<&str>) -> Option<String> {
    match make {
            Some(make) if !make_has_as_built(make) => Some(format!(
                "as-built files in this format are issued for Ford and Mazda vehicles, and this vehicle is a {make}. Importing one here is not supported: its blocks are numbered for Ford's layout (block N is data identifier 0xDE00 + (N - 1)), so on another make its values would be read against identifiers that mean something else."
            )),
            _ => None,
        }
}

impl DiagnosticService {
    /// Whether an as-built file would tell us anything, and how to get one.
    ///
    /// # Why this is worth saying unprompted
    ///
    /// An as-built file covers the **whole vehicle**. Measured on a 2019 F-250:
    /// the file held 29 modules against the six that were awake on the bus.
    /// Configuration for a module that is asleep, or on a bus this adapter
    /// cannot reach, is in it regardless — and no amount of scanning gets at
    /// that.
    ///
    /// The friction is not the account, which is free. It is knowing the file
    /// exists at all. So this says so, with the VIN ready to paste.
    ///
    /// **Not automated retrieval.** Measured 2026-09-10: `GET /AsBuilt`
    /// answers `302` to a login page, for everybody, so an "try online first"
    /// step would fail for every user and cost only latency. Getting past it
    /// would mean handling somebody's manufacturer credentials, which this
    /// project does not do, and automated retrieval from a login-gated service
    /// is against its terms besides. Notice, guide, import. Not scrape.
    ///
    /// Touches nothing.
    pub fn as_built_status(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("as_built_status", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::IMPORT_AS_BUILT, initiator)
            .map(|_| self.as_built_status_inner());
        self.finish("as_built_status", capabilities::IMPORT_AS_BUILT, t0, outcome)
    }

    fn as_built_status_inner(&self) -> Payload {
        let identity = self.identity();
        let vin = identity.settled("vin").map(String::from);

        let Some(vin) = vin else {
            return Payload {
                data: Some(serde_json::json!({
                    "held": false,
                    "vin": serde_json::Value::Null,
                    "why_not_yet":
                        "An as-built file is issued per vehicle and found by VIN, and no single \
                         VIN has been established for this vehicle yet.",
                })),
                warnings: vec![Warning::info(
                    "vin_not_established",
                    if identity.contested().iter().any(|f| f.field == "vin") {
                        "Two sources gave different VINs for this vehicle, so there is no way to \
                         know which file would be the right one. That disagreement is worth \
                         resolving before importing anything."
                    } else {
                        "Identify the vehicle first. The VIN is what an as-built file is filed \
                         under."
                    },
                )],
                ..Default::default()
            };
        };

        let held = self.store.as_built(&vin).ok().flatten();
        let modules_awake = self.store.modules(&self.session.id).map(|m| m.len()).unwrap_or(0);
        let make = identity.settled("make");
        let unsupported_reason = as_built_unsupported_reason(make);
        let download_page = as_built_download_page(make);
        let how_to_get_one = match download_page {
            Some(_) => serde_json::json!([
                "Ford publishes it per VIN on the Motorcraft service site. The account is \
                 free; knowing the file exists is the hard part.",
                format!("Search for this VIN: {vin}"),
                "Download the .ab file and import it below. It stays on this machine.",
            ]),
            None => serde_json::json!([
                "The manufacturer keeps one per VIN, in the same .ab format Ford uses.",
                format!("It is filed under this VIN: {vin}"),
                "If you have the .ab file, import it below. It stays on this machine.",
            ]),
        };
        let mut warnings = Vec::new();
        if held.is_none() {
            warnings.push(Warning::info(
                "as_built_not_imported",
                format!(
                    "No as-built file has been imported for {vin}. Without one, this app only \
                     knows about the {modules_awake} module(s) currently answering on the bus."
                ),
            ));
        }
        if unsupported_reason.is_none() && make.is_some_and(|m| !as_built_layout_measured(m)) {
            warnings.push(Warning::info("as_built_layout_unmeasured", AS_BUILT_LAYOUT_UNMEASURED));
        }

        Payload {
            data: Some(serde_json::json!({
                "held": held.is_some(),
                "vin": vin,
                "imported_at": held.as_ref().map(|h| h.imported_at.clone()),
                "source": held.as_ref().and_then(|h| h.source.clone()),
                "modules_awake_on_the_bus": modules_awake,
                "supported_on_this_make": unsupported_reason.is_none(),
                "why_not_supported": unsupported_reason.as_deref(),
                "download_page": download_page,
                "what_it_would_add":
                    "The manufacturer's record of how this exact vehicle was configured at the \
                     factory, for every module on it - including any asleep right now, and any \
                     on a bus this adapter cannot reach. It is also the only way to see what a \
                     setting was originally, which is what tells you whether something has been \
                     changed since.",
                "how_to_get_one": how_to_get_one,
                "what_it_is_not":
                    "A snapshot of how the vehicle left the factory, not how it is now. Anything \
                     a dealer or a previous owner changed since is not in it - which is exactly \
                     what makes comparing it against a live read worth doing.",
            })),
            warnings,
            ..Default::default()
        }
    }

    /// Import an as-built file for the connected vehicle.
    ///
    /// `text` is the file's contents; `source` names where it came from so a
    /// wrong import is traceable to a file rather than blamed on the app.
    ///
    /// # The VIN check is the point
    ///
    /// The file contains the VIN it was issued for, and this refuses any file
    /// whose VIN is not the connected vehicle's. Importing somebody else's
    /// as-built would silently hand you another vehicle's configuration — with
    /// nothing about it looking wrong, because it is a perfectly valid file
    /// describing a perfectly real truck.
    ///
    /// Refusing is not a judgement about the file. It is a statement that this
    /// app cannot tell what that file means for *this* vehicle, which is true.
    ///
    /// Stored locally against the VIN and nothing else. Never uploaded, never
    /// shared: it is one person's vehicle identity plus its configuration.
    pub fn import_as_built(
        &mut self,
        text: &str,
        source: Option<&str>,
        initiator: &str,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "import_as_built",
            initiator,
            serde_json::json!({ "bytes": text.len(), "source": source }),
        );
        let outcome = self
            .authorize(capabilities::IMPORT_AS_BUILT, initiator)
            .and_then(|_| self.import_as_built_inner(text, source));
        self.finish("import_as_built", capabilities::IMPORT_AS_BUILT, t0, outcome)
    }

    fn import_as_built_inner(&mut self, text: &str, source: Option<&str>) -> AimResult<Payload> {
        let data = aim_decoders::AsBuiltData::parse(text).map_err(|e| {
            AimError::new(
                ErrorCode::BadRequest,
                format!(
                    "this does not look like an as-built file: {e}. One is XML with elements \
                     labelled like \"726-15-01\"."
                ),
            )
        })?;

        let identity = self.identity();
        let Some(vehicle_vin) = identity.settled("vin") else {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                "no single VIN has been established for the connected vehicle, so there is \
                 nothing to check this file against. An as-built file belongs to one vehicle and \
                 is only safe to use on that one.",
            ));
        };
        if let Some(reason) = as_built_unsupported_reason(identity.settled("make")) {
            return Err(AimError::new(ErrorCode::PreconditionFailed, reason));
        }
        let layout_unmeasured =
            identity.settled("make").is_some_and(|m| !as_built_layout_measured(m));

        let Some(file_vin) = data.vin.as_deref() else {
            return Err(AimError::new(
                ErrorCode::BadRequest,
                "this file carries no VIN, so there is no way to tell which vehicle it \
                 describes. A genuine as-built file names the vehicle it was issued for.",
            ));
        };

        if !file_vin.eq_ignore_ascii_case(vehicle_vin) {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                format!(
                    "this file was issued for {file_vin} and the connected vehicle is \
                     {vehicle_vin}. It is not being imported. Nothing is wrong with the file - it \
                     describes a real vehicle correctly, just not this one, and its values would \
                     be another truck's configuration presented as yours."
                ),
            ));
        }

        let json = serde_json::to_string(&data).map_err(|e| {
            AimError::new(ErrorCode::StorageError, format!("could not store the parsed file: {e}"))
        })?;
        self.store.store_as_built(file_vin, source, &json)?;

        // Which of these the bus could have told us, and which it could not.
        // The second number is the whole argument for importing the file.
        let on_the_bus: Vec<String> = self
            .store
            .modules(&self.session.id)
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m.request_address.clone().or_else(|| Some(m.address.clone())))
            .collect();
        let unreachable = data
            .modules
            .keys()
            .filter(|addr| !on_the_bus.iter().any(|m| m.eq_ignore_ascii_case(addr)))
            .count();

        Ok(Payload {
            data: Some(serde_json::json!({
                "imported": true,
                "vin": file_vin,
                "modules": data.modules.len(),
                "lines": data.line_count(),
                "modules_not_answering_on_the_bus": unreachable,
                "source": source,
            })),
            warnings: vec![
                Warning::info(
                    "as_built_is_a_factory_snapshot",
                    "This records how the vehicle left the factory. Anything a dealer, a \
                     previous owner or this app has changed since is not in it - so where it \
                     disagrees with a live read, the live read is what the vehicle is now and \
                     the difference is the history.",
                ),
                Warning::info(
                    "as_built_stays_here",
                    "This file names your vehicle, so it is stored on this machine only. It is \
                     never uploaded, and it will never be included in a profile shared with \
                     anybody else.",
                ),
            ]
            .into_iter()
            .chain(
                layout_unmeasured.then(|| {
                    Warning::info("as_built_layout_unmeasured", AS_BUILT_LAYOUT_UNMEASURED)
                }),
            )
            .collect(),
            ..Default::default()
        })
    }

    /// Forget the as-built file held for the connected vehicle.
    ///
    /// As easy as importing one, deliberately: it is somebody's vehicle
    /// identity and its configuration, and data you cannot remove is data you
    /// did not really choose to keep.
    pub fn forget_as_built(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("forget_as_built", initiator, serde_json::json!({}));
        let outcome = self.authorize(capabilities::IMPORT_AS_BUILT, initiator).and_then(|_| {
            let identity = self.identity();
            let Some(vin) = identity.settled("vin") else {
                return Err(AimError::new(
                    ErrorCode::PreconditionFailed,
                    "no VIN has been established, so there is nothing to forget.",
                ));
            };
            let removed = self.store.forget_as_built(vin)?;
            Ok(Payload {
                data: Some(serde_json::json!({ "removed": removed, "vin": vin })),
                ..Default::default()
            })
        });
        self.finish("forget_as_built", capabilities::IMPORT_AS_BUILT, t0, outcome)
    }

    /// Evaluate a proposed configuration change without performing it.
    ///
    /// Read-only by construction: it inspects catalogue data and what has
    /// already been observed about this session, and sends nothing. The result
    /// is the full list of checks so a person can see every reason a change
    /// would or would not go ahead, rather than a bare "unavailable".
    pub fn preview_configuration_change(
        &mut self,
        feature_id: &str,
        desired: crate::config::DesiredValue,
        initiator: &str,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "preview_configuration_change",
            initiator,
            serde_json::json!({ "feature_id": feature_id, "desired": desired }),
        );
        let outcome = self
            .authorize(capabilities::PREVIEW_CHANGE, initiator)
            .and_then(|_| self.preview_inner(feature_id, desired));
        self.finish("preview_configuration_change", capabilities::PREVIEW_CHANGE, t0, outcome)
    }

    fn preview_inner(
        &mut self,
        feature_id: &str,
        desired: crate::config::DesiredValue,
    ) -> AimResult<Payload> {
        let modules: Vec<String> =
            self.store.modules(&self.session.id)?.into_iter().map(|m| m.module_key).collect();
        let gates = self.write_gates_known_open();
        let gateway = self.gateway();
        let caps = self.adapter.capabilities();
        let request = crate::config::ChangeRequest { feature_id: feature_id.to_string(), desired };
        let ctx = crate::config::ChangeContext {
            vehicle: self.vehicle.as_ref(),
            adapter: Some(&caps),
            modules_present: &modules,
            saw_truncated_response: self.saw_truncated_response,
            battery_voltage: self.conditions.battery_voltage,
            max_level: aim_safety::MAX_ENABLED_LEVEL,
            write_gate_open_modules: &gates,
            gateway: gateway.as_ref(),
        };
        let mut plan =
            crate::config::plan_change(&request, self.decoders.features.get(feature_id), &ctx);

        let mut warnings = Vec::new();

        // The same preconditions the write is authorised against, measured the
        // same way and reported as checks alongside the rest.
        //
        // A preview that omitted them was not a preview of the write; it was a
        // preview of the parts of the write that happened to be implemented in
        // this function. The gap showed up as "can apply: yes" followed by a
        // refusal, which is the single worst thing this screen can do.
        let note = self.establish_write_conditions();
        if let Some(n) = note {
            warnings.push(Warning::info("write_conditions_measured", n));
        }

        // What this would actually do to the module, read from the vehicle now.
        //
        // Not a rehearsal of the catalogue: the record comes off the truck in
        // front of us, so a mapping aimed at the wrong byte is visible here
        // rather than after it has landed.
        plan.bytes = self.describe_byte_change(feature_id, desired);
        if plan.bytes.as_ref().is_some_and(|b| b.already_as_asked) {
            warnings.push(Warning::info(
                "already_as_asked",
                "This setting is already what you are asking for. Applying it would write the \
                 bytes that are already there, which changes nothing.",
            ));
        }
        for precondition in self.gate.registry().preconditions(capabilities::WRITE_FEATURE) {
            let outcome = self.conditions.check(&precondition);
            let passed = outcome.is_ok();
            if !passed {
                plan.can_apply = false;
                // Measuring the gate would no longer be enough on its own, so
                // it must not be offered as the way through. The engine is the
                // person's to switch off; asking the module first and then
                // refusing anyway would be a step taken for nothing.
                plan.needs_write_gate_probe = false;
            }
            plan.checks.push(crate::config::Check {
                // Not prefixed. These codes already read as conditions of the
                // vehicle — "vehicle_stationary", "engine_off" — and a prefix
                // produced "vehicle_vehicle_stationary" on screen.
                id: precondition.code().to_string(),
                question: precondition.question().to_string(),
                passed,
                detail: outcome.err(),
                // Every one of these is a situation, not a limit of the build.
                // Turning the key or stopping the truck changes the answer.
                blocking_by_design: false,
            });
        }
        if !plan.can_apply {
            let permanent = plan.checks.iter().any(|c| !c.passed && c.blocking_by_design);
            warnings.push(if permanent {
                Warning::info(
                    "change_refused_by_design",
                    "This change will not be made by this build. The preview \
                     shows every check so the reason is visible.",
                )
            } else {
                Warning::info(
                    "change_not_possible_yet",
                    "This change cannot be made in the current situation. Each \
                     failed check says what would have to be true.",
                )
            });
        }

        Ok(Payload {
            data: Some(serde_json::to_value(&plan).unwrap_or(serde_json::Value::Null)),
            warnings,
            ..Default::default()
        })
    }

    /// Read one feature's current setting from the vehicle.
    ///
    /// This is the operation everything else about configuration stands on. A
    /// change needs a before-state to show and an after-state to verify
    /// against, and a mapping nobody has measured yet cannot be investigated
    /// without being able to read the record it supposedly lives in.
    ///
    /// It is L0 and read-only, and the assistant may use it.
    ///
    /// A feature with no executable mapping is **not an error**. It answers
    /// with what is known, what is not, and what would establish the rest —
    /// because "this app does not support that" and "nobody has measured where
    /// that bit lives on your vehicle" are different sentences, and only one of
    /// them is a dead end.
    pub fn read_feature(&mut self, feature_id: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_feature",
            initiator,
            serde_json::json!({ "feature_id": feature_id }),
        );
        let outcome = self
            .authorize(capabilities::READ_FEATURE, initiator)
            .and_then(|_| self.read_feature_inner(feature_id));
        self.finish("read_feature", capabilities::READ_FEATURE, t0, outcome)
    }

    /// What on this vehicle is no longer how the factory built it.
    ///
    /// Reads each module the as-built file describes and compares it against
    /// the factory record. Every difference is a byte somebody changed — a
    /// dealer, a previous owner, a workshop, or this application.
    ///
    /// # Why this is worth its own capability
    ///
    /// It answers three questions that otherwise need a specialist. Somebody
    /// buying a vehicle learns what has been altered. Somebody diagnosing one
    /// learns whether a setting was ever touched, which a live read alone
    /// cannot tell them. And anybody working out where a feature lives gets the
    /// search narrowed from every byte in a module to the few that have moved —
    /// which is the difference between mapping a setting in an afternoon and
    /// mapping it never.
    ///
    /// # What it is not
    ///
    /// It says a byte changed. It does not say what that byte means: no
    /// manufacturer publishes that, and this project will not invent it. A
    /// difference here is a place to look, not a finding.
    pub fn compare_to_factory(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("compare_to_factory", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::READ_FEATURE, initiator)
            .and_then(|_| self.compare_to_factory_inner());
        self.finish("compare_to_factory", capabilities::READ_FEATURE, t0, outcome)
    }

    fn compare_to_factory_inner(&mut self) -> AimResult<Payload> {
        self.require_usable()?;
        let Some(file) = self.as_built() else {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                "no as-built file has been imported for this vehicle, so there is nothing to \
                 compare against. The manufacturer publishes one per VIN; the Settings on the car \
                 screen says how to get it.",
            ));
        };

        let now = aim_types::now().to_rfc3339();
        let mut compared = Vec::new();
        let mut unreachable = Vec::new();
        let mut differences = 0usize;

        // Grouped by bus, and each bus visited once.
        //
        // This switched per module and read five of twenty-nine before the rest
        // went silent — measured on a 2019 F-250 on 2026-09-12. Every switch
        // back to the primary bus renegotiates the protocol from scratch, so
        // twenty-nine modules meant fifty-eight renegotiations, and the link
        // stopped answering partway through. Ordering the work by bus turns
        // that into one switch out and one back.
        let mut addresses: Vec<String> = file.modules.keys().cloned().collect();
        addresses.sort_by_key(|address| {
            // Unknown buses sort with the primary: nothing is switched for a
            // module no scan has placed, so they belong with the ones already
            // reachable from where the adapter is.
            match self.bus_for_request_address(address) {
                Some(VehicleBus::Secondary) => 1,
                _ => 0,
            }
        });

        let started_on = self.adapter.current_bus();

        for address in addresses {
            let Some(factory) = crate::capture::factory_capture(&file, &address, now.clone())
            else {
                continue;
            };

            let dids: Vec<u16> = factory.records.keys().copied().collect();
            // Stay on whichever bus this module needs; the ordering above means
            // that is at most one change, not one per module.
            let _ = self.reach_module(&address);
            let live = self.read_config_in_batches(&address, &dids);

            let live = match live {
                Ok(live) => live,
                // A module that does not answer is not a module that agrees
                // with the factory. Reported separately, because a silent
                // module counted as "unchanged" is how a comparison becomes a
                // reassuring lie.
                Err(e) => {
                    unreachable.push(serde_json::json!({
                        "module": address,
                        "blocks_in_the_file": dids.len(),
                        "why": e.message,
                    }));
                    continue;
                }
            };

            let diff = crate::capture::diff(&factory, &live);
            differences += diff.changes.len();
            compared.push(serde_json::json!({
                "module": address,
                "blocks_compared": dids.len(),
                "comparable": diff.is_comparable(),
                "changes": diff.changes,
                // A block the module returned at a different length than the
                // file records is not a changed setting; it is a sign the two
                // are not describing the same thing.
                "length_mismatches": diff.length_mismatches,
                "only_in_the_file": diff.only_in_before,
                "only_on_the_vehicle": diff.only_in_after,
            }));
        }

        // One trip back, at the end, rather than one per module.
        if self.adapter.current_bus() != started_on {
            if let Err(e) = self.adapter.select_bus(started_on) {
                tracing::warn!(error = %e, "cannot return to the starting bus after comparing");
            }
        }

        let mut warnings = vec![Warning::info(
            "a_difference_is_not_a_finding",
            "Each difference is a byte that is not what the factory wrote. What it controls is \
             not recorded anywhere this app can read, so treat these as places to look rather \
             than as settings that have been identified.",
        )];
        if !unreachable.is_empty() {
            warnings.push(Warning::caution(
                "some_modules_did_not_answer",
                format!(
                    "{} of the modules in the file did not answer, so nothing is known about \
                     whether they still match it. They are listed separately rather than counted \
                     as unchanged.",
                    unreachable.len()
                ),
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "vin": file.vin,
                "modules_in_the_file": file.modules.len(),
                "modules_compared": compared.len(),
                "modules_that_did_not_answer": unreachable,
                "bytes_differing": differences,
                "modules": compared,
            })),
            warnings,
            ..Default::default()
        })
    }

    /// Read a module's configuration however many identifiers it holds.
    ///
    /// One capture is capped, because a capture is a loop over caller-supplied
    /// input that puts traffic on a vehicle bus. A comparison's input is not
    /// caller-supplied — it is however many blocks the manufacturer's own file
    /// records — and on a 2019 F-250 one module holds more than the cap, so the
    /// whole module was skipped with a message about capture limits that had
    /// nothing to do with the vehicle.
    ///
    /// The cap still applies per request; this just makes several.
    fn read_config_in_batches(
        &mut self,
        address: &str,
        dids: &[u16],
    ) -> AimResult<crate::capture::ConfigCapture> {
        const BATCH: usize = 64;
        let mut records = std::collections::BTreeMap::new();
        let mut last_error = None;

        for chunk in dids.chunks(BATCH) {
            match self.read_config(address, chunk, Some(String::from("as it is now"))) {
                Ok((capture, _missing)) => records.extend(capture.records),
                // A batch that returns nothing is not fatal while another might
                // still answer: a module can hold the second half of what the
                // file records and none of the first.
                Err(e) => last_error = Some(e),
            }
        }

        if records.is_empty() {
            return Err(last_error.unwrap_or_else(|| {
                AimError::new(
                    ErrorCode::NoData,
                    format!("the module at {address} returned nothing"),
                )
            }));
        }

        Ok(crate::capture::ConfigCapture {
            module: address.to_string(),
            records,
            taken_at: aim_types::now().to_rfc3339(),
            label: Some(String::from("as it is now")),
        })
    }

    /// Which bus a module answering at this request address was found on.
    ///
    /// `None` when no scan has seen it, in which case the caller must not
    /// switch anywhere: a guess would move the adapter off a bus that is
    /// working for a module that may be reachable right where it is.
    ///
    /// The primary bus wins when a module was found on both. That is not
    /// hypothetical — a 2019 F-250 exposes the module holding its door-lock
    /// configuration at `72E` on the legislated bus as well as on the body bus,
    /// because the gateway forwards diagnostics for it. Staying put is faster,
    /// and it is how that vehicle's one verified configuration write worked
    /// before anything here could change bus at all.
    fn bus_for_request_address(&self, address: &str) -> Option<VehicleBus> {
        let on = |modules: Vec<Module>| -> Vec<VehicleBus> {
            modules
                .iter()
                .filter(|m| m.request_address.as_deref() == Some(address))
                .map(|m| VehicleBus::of_module_key(&m.module_key))
                .collect()
        };
        let mut buses = on(self.store.modules(&self.session.id).ok()?);
        // Not heard from yet this time, but this car has answered here before.
        if buses.is_empty() {
            buses = on(self.modules_on_record());
        }

        match buses.contains(&VehicleBus::Primary) {
            true => Some(VehicleBus::Primary),
            false => buses.first().copied(),
        }
    }

    /// Put the adapter on the bus this module answers on.
    ///
    /// Returns the bus to go back to, when a change was made. Most of a vehicle
    /// is not on the legislated bus — 29 of 36 modules on the truck this was
    /// measured against — and a feature whose module sits there cannot be read
    /// or written from where the adapter starts.
    fn reach_module(&mut self, address: &str) -> Option<VehicleBus> {
        let wanted = self.bus_for_request_address(address)?;
        let home = self.adapter.current_bus();
        if wanted == home {
            return None;
        }
        match self.adapter.select_bus(wanted) {
            Ok(()) => {
                tracing::info!(address, bus = ?wanted, "switched bus to reach a module");
                Some(home)
            }
            // Reported by the read that follows, which will fail with the
            // module's own silence rather than with a bus error nobody asked
            // about. Switching back is unnecessary: nothing moved.
            Err(e) => {
                tracing::warn!(error = %e, address, "cannot switch to this module's bus");
                None
            }
        }
    }

    /// Undo [`Self::reach_module`]. Safe to call with `None`.
    fn restore_bus(&mut self, home: Option<VehicleBus>) {
        let Some(home) = home else { return };
        if let Err(e) = self.adapter.select_bus(home) {
            tracing::warn!(error = %e, "cannot return to the previous bus");
        }
    }

    fn read_feature_inner(&mut self, feature_id: &str) -> AimResult<Payload> {
        let Some(feature) = self.decoders.features.get(feature_id) else {
            return Err(AimError::new(
                ErrorCode::NotFound,
                format!(
                    "no feature {feature_id} in the catalogue. A feature has to be described in \
                     a data file before it can be read."
                ),
            ));
        };
        let name = feature.name.clone();
        let modules = feature.modules.clone();
        let source = feature.source.clone();
        let verification = feature.verification;
        let write_evidence = feature.write_verification.clone();
        let writable = feature.support() == aim_decoders::FeatureSupport::Writable;
        let target = feature.mapping.as_ref().and_then(|m| m.as_data_identifier());
        let relevance = {
            let c = self.knowledge_context();
            self.decoders
                .features
                .get(feature_id)
                .map(|f| f.applies_to.relevance(c.make.as_deref(), c.year, c.vin.as_deref()))
        };
        let from_a_similar_vehicle =
            relevance == Some(aim_decoders::features::MappingRelevance::Candidate);

        // No executable mapping. Report it as an open question with the steps
        // that would close it, rather than as a refusal.
        let Some(target) = target else {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "feature_id": feature_id,
                    "name": name,
                    "known": true,
                    "readable": false,
                    "state": serde_json::Value::Null,
                    "owning_modules": modules,
                    "what_is_known": "This vehicle family is described as having this feature.",
                    "what_is_missing":
                        "Which data identifier and which bits hold the setting on this vehicle. \
                         Nobody has measured it, and this app will not guess at one.",
                    "how_to_establish": [
                        "Read and save the owning module's configuration.",
                        "Change the setting once with a tool already known to do it correctly.",
                        "Read the configuration again.",
                        "The bits that moved are the mapping. Record where it came from.",
                    ],
                })),
                warnings: vec![Warning::info(
                    "mapping_not_measured",
                    "The setting cannot be read yet because nobody has recorded where it lives \
                     on this vehicle. That is a gap rather than a refusal, and a profile file \
                     closes it without a new version of the app.",
                )],
                ..Default::default()
            });
        };

        let addr = RequestTarget::Physical(target.module.clone());
        let request = aim_protocols::UdsRequest::read_data_by_identifier(target.did).to_bytes();
        // Go to where this module answers, if that is somewhere else. Most of a
        // vehicle is not on the legislated bus, and the settings people want to
        // change are mostly on the modules that are not.
        let home = self.reach_module(&target.module);
        // The live read is the answer whenever there is one. When there is not
        // — the module is asleep, or sits on a bus this adapter cannot reach —
        // an imported as-built file may still hold the record, because the file
        // covers the whole vehicle rather than whatever happens to be awake.
        // Measured on a 2019 F-250: 29 modules in its as-built file, and 29 on
        // its second bus once this build could reach one. The file used to be
        // the only way to see most of them; it is now the way to see what they
        // left the factory as, which is a different and still useful thing.
        //
        // Reported as what it is. The factory value is not the current value,
        // and a person told "AutoLock is off" when the app never spoke to the
        // door module has been told something it does not know.
        let (record, from_the_file) =
            match self.read_did(&request, &addr, Duration::from_millis(2000), target.did, None) {
                Ok(record) => (record, false),
                Err(live_error) => {
                    let fallback = self.as_built().and_then(|file| {
                        let block = aim_decoders::AsBuiltData::block_for_did(target.did)?;
                        let bytes = file.module(&target.module)?.get(&block)?.bytes.clone();
                        Some(bytes)
                    });
                    match fallback {
                        Some(bytes) => (bytes, true),
                        None => {
                            // Before the error leaves: an adapter abandoned on
                            // the bus a failed read went looking on would make
                            // every unrelated request afterwards fail in a way
                            // nobody would connect to reading a feature.
                            self.restore_bus(home);
                            return Err(live_error);
                        }
                    }
                }
            };
        self.restore_bus(home);
        let state = target.current(&record);

        let mut warnings = Vec::new();
        if state.is_none() {
            warnings.push(Warning::caution(
                "value_matches_neither_state",
                "The module answered, but the bits this mapping describes hold a value that is \
                 neither the documented on nor the documented off. The mapping may be wrong for \
                 this vehicle; nothing was changed.",
            ));
        }
        if verification != aim_types::VerificationStatus::Verified {
            warnings.push(Warning::caution(
                "mapping_unverified",
                "This mapping has not been verified against a known-good tool on this model. It \
                 can be read and shown; it cannot be written.",
            ));
        }

        // Predict and check. The mapping came off a different vehicle, so the
        // only thing that can settle whether it holds *here* is somebody
        // looking. State the prediction plainly enough to be wrong — "I think
        // this is currently on; does your vehicle agree?" — because a
        // prediction nobody can falsify is not evidence, it is a claim.
        //
        // Nothing is written to find this out, which is strictly better than
        // discovering it by writing.
        let prediction = from_a_similar_vehicle.then(|| {
            let reads_as = match state {
                Some(true) => "ON",
                Some(false) => "OFF",
                None => "neither on nor off",
            };
            serde_json::json!({
                "claim": format!("this mapping says {name} is currently {reads_as}"),
                "ask": format!(
                    "Does your vehicle agree that {name} is {reads_as} right now? Check it the \
                     way you normally would - the dash menu, the switch, or the behaviour \
                     itself.",
                ),
                "if_it_agrees":
                    "That is real evidence the mapping holds on this vehicle. Toggle the setting \
                     with the vehicle's own controls and read again: if the bit moves the way \
                     this mapping predicts, that is confirmation, measured on your vehicle, \
                     without anything having been written.",
                "if_it_disagrees":
                    "Then this mapping does not describe your vehicle, and it will not be used \
                     on it. That is a useful result: it was measured on a truck that resembles \
                     yours, and now we know the resemblance does not reach this setting.",
                "readable": true,
                "writable": false,
            })
        });
        if from_the_file {
            warnings.push(Warning::caution(
                "read_from_the_as_built_file",
                format!(
                    "The module at {} did not answer, so this came from the imported as-built \
                     file instead. That is how the vehicle left the factory, not how it is now: \
                     anything changed since - by a dealer, a previous owner, or this app - will \
                     not show. It is worth having because the file covers modules that are \
                     asleep or on a bus this adapter cannot reach; it is not a live reading.",
                    target.module
                ),
            ));
        }
        if from_a_similar_vehicle {
            warnings.push(Warning::caution(
                "mapping_from_a_similar_vehicle",
                format!(
                    "{} It was read, not written, and it will not be written on this basis \
                     however well the reading matches.",
                    Authority::MeasuredOnSimilarVehicle.explain()
                ),
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "feature_id": feature_id,
                "name": name,
                "known": true,
                "readable": true,
                "state": state,
                "module": target.module,
                "did": format!("{:04X}", target.did),
                "record": aim_types::hex(&record),
                "owning_modules": modules,
                "mapping_source": source,
                "verification": verification,
                "write_evidence": write_evidence,
                // A candidate is never writable on this basis, whatever the
                // feature's own evidence says: that evidence is about a
                // different vehicle.
                "writable": writable && !from_a_similar_vehicle && !from_the_file,
                "measured_on_this_vehicle": !from_a_similar_vehicle,
                "check_this": prediction,
                // A value from the file is the factory's, and a module that
                // would not answer a read is not one to write either.
                "read_from_the_as_built_file": from_the_file,
                "authority": if from_the_file {
                    Authority::OwnerSuppliedOemData.as_str()
                } else {
                    Authority::MeasuredThisSession.as_str()
                },
            })),
            warnings,
            ..Default::default()
        })
    }

    /// Read a set of configuration records off one module.
    ///
    /// The first half of the procedure that turns an unmapped feature into a
    /// mapped one: capture, change the setting with a tool that already knows
    /// how, capture again, and compare.
    ///
    /// The identifiers are supplied rather than discovered. Sweeping all 65536
    /// of them is tens of minutes of bus traffic for a result that is mostly
    /// negative responses, and there is no standard that says where a given
    /// manufacturer keeps configuration - so the caller says which to read, and
    /// a module that does not have one answers so without drama.
    ///
    /// Read-only. L0, and the assistant may use it.
    pub fn capture_configuration(
        &mut self,
        module: &str,
        dids: &[u16],
        label: Option<String>,
        initiator: &str,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "capture_configuration",
            initiator,
            serde_json::json!({ "module": module, "identifiers": dids.len() }),
        );
        let outcome = self
            .authorize(capabilities::READ_FEATURE, initiator)
            .and_then(|_| self.capture_inner(module, dids, label));
        self.finish("capture_configuration", capabilities::READ_FEATURE, t0, outcome)
    }

    /// Read a module's configuration into a capture.
    ///
    /// Extracted so that capturing and comparing-to-factory read a vehicle the
    /// same way. Two loops that both "read some identifiers" drift, and a
    /// comparison that read differently from the capture it is compared against
    /// would produce differences that are artefacts of this code rather than
    /// facts about the vehicle.
    ///
    /// Returns the identifiers the module did not hold alongside the capture:
    /// that is a fact about the module worth reporting, not an error.
    fn read_config(
        &mut self,
        module: &str,
        dids: &[u16],
        label: Option<String>,
    ) -> AimResult<(crate::capture::ConfigCapture, Vec<String>)> {
        // A cap, because this is a loop over caller-supplied input that puts
        // traffic on a vehicle bus.
        const MAX_IDENTIFIERS: usize = 64;
        if dids.is_empty() {
            return Err(AimError::new(
                ErrorCode::BadRequest,
                "capturing configuration needs at least one data identifier to read",
            ));
        }
        if dids.len() > MAX_IDENTIFIERS {
            return Err(AimError::new(
                ErrorCode::BadRequest,
                format!("at most {MAX_IDENTIFIERS} identifiers can be read in one capture"),
            ));
        }

        let addr = RequestTarget::Physical(module.to_string());
        let request_budget = Duration::from_millis(2000);
        let mut records = std::collections::BTreeMap::new();
        let mut missing = Vec::new();

        for &did in dids {
            let request = aim_protocols::UdsRequest::read_data_by_identifier(did).to_bytes();
            match self.read_did(&request, &addr, request_budget, did, None) {
                Ok(record) => {
                    records.insert(did, record);
                }
                // A module that does not hold this identifier is a fact about
                // the module, not a failure of the capture.
                Err(_) => missing.push(format!("{did:04X}")),
            }
        }

        if records.is_empty() {
            return Err(AimError::new(
                ErrorCode::NoData,
                format!(
                    "the module at {module} returned none of the {} identifiers asked for. \
                     Either it holds no configuration, or it keeps it somewhere else.",
                    dids.len()
                ),
            ));
        }

        let capture = crate::capture::ConfigCapture {
            module: module.to_string(),
            records: records.clone(),
            taken_at: aim_types::now().0.to_string(),
            label,
        };

        Ok((capture, missing))
    }

    fn capture_inner(
        &mut self,
        module: &str,
        dids: &[u16],
        label: Option<String>,
    ) -> AimResult<Payload> {
        self.require_can("Capturing configuration")?;
        // On the module's own bus. Third path to need this and the third to
        // have been written without it — see the note on `reach_module`. A
        // capture asked on the wrong bus returns nothing and reports it as a
        // module that holds no configuration, which is a statement about the
        // vehicle made from a question asked down the wrong wire.
        let home = self.reach_module(module);
        let result = self.read_config(module, dids, label);
        self.restore_bus(home);
        let (capture, missing) = result?;
        let records = capture.records.clone();

        let mut warnings = Vec::new();
        if !missing.is_empty() {
            warnings.push(Warning::info(
                "identifiers_not_held",
                format!(
                    "{} of the identifiers asked for are not held by this module: {}",
                    missing.len(),
                    missing.join(", ")
                ),
            ));
        }

        // Stored, so that this can be the "before" of a comparison made next
        // week. A capture that lived only in an HTTP response could only ever
        // be compared with another one taken in the same sitting, which is not
        // how somebody changes a setting on their own vehicle.
        let stored_id = match serde_json::to_string(&capture) {
            Ok(json) => self
                .store
                .record_capture(
                    &self.session.id,
                    self.session.vehicle_id.as_ref().map(|v| v.as_str()),
                    &format!("ECU_{module}"),
                    capture.label.as_deref(),
                    &capture.taken_at,
                    &json,
                )
                .ok(),
            Err(_) => None,
        };
        if stored_id.is_none() {
            warnings.push(Warning::caution(
                "capture_not_stored",
                "This capture could not be saved, so it will not be available to compare \
                 against later. It is still returned in full here — keep it if you need it.",
            ));
        }
        if self.session.vehicle_id.is_none() {
            warnings.push(Warning::info(
                "capture_not_linked_to_a_vehicle",
                "No vehicle has been identified in this session, so this capture is saved \
                 without one and will not be found by a later search for this vehicle's \
                 captures. Running identify_vehicle first avoids that.",
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "capture_id": stored_id,
                "capture": capture,
                "records_read": records.len(),
                "hex": records
                    .iter()
                    .map(|(d, r)| (format!("{d:04X}"), aim_types::hex(r)))
                    .collect::<std::collections::BTreeMap<_, _>>(),
                "next_step":
                    "Change the setting once, using the vehicle's own controls or a tool already \
                     known to do it correctly. Then capture the same identifiers again and \
                     compare the two. The comparison reports only the bits that moved.",
            })),
            warnings,
            ..Default::default()
        })
    }

    /// Every capture stored for the vehicle in this session, newest first.
    ///
    /// This is what makes the loop usable across days: today's capture finds
    /// last week's without anybody having kept a JSON blob in a text file.
    pub fn list_captures(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("list_captures", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::READ_FEATURE, initiator)
            .and_then(|_| self.list_captures_inner());
        self.finish("list_captures", capabilities::READ_FEATURE, t0, outcome)
    }

    fn list_captures_inner(&mut self) -> AimResult<Payload> {
        let Some(vehicle_id) = self.session.vehicle_id.clone() else {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                "no vehicle has been identified in this session, so there is nothing to look up \
                 captures for. Run identify_vehicle first.",
            ));
        };
        let captures = self.store.captures_for_vehicle(vehicle_id.as_str())?;
        Ok(Payload {
            data: Some(serde_json::json!({
                "vehicle_id": vehicle_id.as_str(),
                "count": captures.len(),
                "captures": captures
                    .iter()
                    .map(|c| serde_json::json!({
                        "id": c.id,
                        "module": c.module_key,
                        "label": c.label,
                        "taken_at": c.taken_at,
                        "same_session": c.session_id == self.session.id.as_str(),
                    }))
                    .collect::<Vec<_>>(),
            })),
            ..Default::default()
        })
    }

    /// Change a vehicle setting, having been told to by a person.
    ///
    /// This is the only write path in the app that touches configuration, and
    /// every constraint on it is deliberate:
    ///
    /// * The caller names a **feature id and a value**. It cannot name a module,
    ///   a data identifier, a byte or a bit — those come from the catalogue, so
    ///   an arbitrary write is not expressible rather than merely refused.
    /// * The same plan the preview showed is recomputed here and must still
    ///   pass. A preview that passed ten minutes ago is not authority to write
    ///   now, because the engine may have been started since.
    /// * The record is **read, modified and written whole**, then **read back
    ///   and verified**. A write this app reports as verified is one it has
    ///   seen take effect, not one that merely returned a positive response,
    ///   and one it could not check is reported as unknown rather than as
    ///   either.
    /// * `approval` is a person's, for this feature and this value. It is not
    ///   a string and cannot be made from one: see [`aim_safety::approval`].
    ///   The agent is registered with read-only tools and cannot reach this
    ///   function at all.
    pub fn apply_configuration_change(
        &mut self,
        feature_id: &str,
        desired: crate::config::DesiredValue,
        initiator: &str,
        approval: Option<HumanApproval>,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "apply_configuration_change",
            initiator,
            serde_json::json!({ "feature_id": feature_id, "desired": desired }),
        );
        // Measure what the preconditions are about, before they are checked.
        //
        // They ask whether the vehicle is stationary, whether the engine is
        // off, what the voltage is. Nothing in the configuration flow reads any
        // of that, so the answer was whatever some earlier unrelated request
        // happened to leave behind — and on a truck where nobody had opened the
        // live data screen, that was nothing at all. The write then failed with
        // "vehicle speed has not been read", which is true, and reads as a
        // bookkeeping complaint rather than the safety check it is.
        //
        // The worse half: the preview had already said every check passed. A
        // person saw eleven green ticks, pressed the button, and got a refusal
        // the preview had never mentioned. That is the sequence this is here to
        // end — the preview runs the same measurement, so the two agree.
        //
        // A failure to measure is left to the precondition to report. "We could
        // not read the speed" must still block a write; it is not a reason to
        // assume the truck is parked.
        let note = self.establish_write_conditions();
        let subject = crate::approvals::change(feature_id, desired);
        let outcome = self
            .authorize_change(capabilities::WRITE_FEATURE, initiator, &subject, approval)
            .and_then(|permit| self.apply_change_inner(&permit, feature_id, desired))
            .map(|mut p| {
                if let Some(n) = note {
                    p.warnings.push(Warning::info("write_conditions_measured", n));
                }
                p
            });
        self.finish("apply_configuration_change", capabilities::WRITE_FEATURE, t0, outcome)
    }

    /// The bytes a change would move, read from the vehicle.
    ///
    /// Returns `None` when there is no executable mapping or the record could
    /// not be read. Both are reported by checks that already exist; this exists
    /// to show the change itself, and showing nothing is better than showing a
    /// guess at what the module probably holds.
    fn describe_byte_change(
        &mut self,
        feature_id: &str,
        desired: crate::config::DesiredValue,
    ) -> Option<crate::config::ByteChange> {
        let target = self
            .decoders
            .features
            .get(feature_id)
            .and_then(|f| f.mapping.as_ref().and_then(|m| m.as_data_identifier()))?;

        let home = self.reach_module(&target.module);
        let addr = RequestTarget::Physical(target.module.clone());
        let responder = self.response_address_for(&target.module);
        let read = aim_protocols::UdsRequest::read_data_by_identifier(target.did).to_bytes();
        let before = self.read_did(
            &read,
            &addr,
            Duration::from_millis(2000),
            target.did,
            responder.as_deref(),
        );
        self.restore_bus(home);

        let before = before.ok()?;
        let want_on = matches!(desired, crate::config::DesiredValue::On);
        // The same call the write makes. Two implementations of "what the new
        // record should be" is how a preview comes to show one thing and the
        // write to do another.
        let after = target.apply(&before, want_on).ok()?;
        let index = target.byte as usize;

        Some(crate::config::ByteChange {
            identifier: format!("{:04X}", target.did),
            before: aim_types::hex(&before),
            after: aim_types::hex(&after),
            byte_index: index,
            byte_before: before.get(index).map(|b| format!("{b:02X}")).unwrap_or_default(),
            byte_after: after.get(index).map(|b| format!("{b:02X}")).unwrap_or_default(),
            already_as_asked: before == after,
        })
    }

    /// Read the vehicle state a configuration write is checked against.
    ///
    /// Speed, engine speed and control module voltage, from the engine
    /// controller on the primary bus — the only module obliged to answer for
    /// any of them. Returns a note when it could not, which the caller reports;
    /// it never invents a value, because every one of these readings exists to
    /// stop a write happening at the wrong moment and a default would defeat
    /// all three at once.
    ///
    /// Deliberately cheap and deliberately repeated. Three PIDs is a fraction
    /// of a second, the answers go stale in seconds while a truck is moving,
    /// and a stale "stationary" is the one this must never produce.
    fn establish_write_conditions(&mut self) -> Option<String> {
        let signals: Vec<String> = ["vehicle_speed", "engine_rpm", "control_module_voltage"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        // Whichever primary-bus module answers. On this vehicle that is the
        // engine controller, but which address it sits at is not something to
        // hardcode — the scan already knows, and asking the list is how this
        // keeps working on a vehicle that numbers its modules differently.
        let candidates: Vec<String> = self
            .store
            .modules(&self.session.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| VehicleBus::of_module_key(&m.module_key).answers_obd2())
            .map(|m| m.module_key)
            .collect();

        if candidates.is_empty() {
            return Some(String::from(
                "No module on the emissions bus has been found yet, so vehicle speed, engine \
                 speed and voltage could not be read. Scan for modules first.",
            ));
        }

        for key in &candidates {
            let result = self.read_live_data(key, &signals, "system:preconditions");
            if result.success && !result.values.is_empty() {
                return None;
            }
        }

        Some(format!(
            "Asked {} module(s) on the emissions bus for vehicle speed, engine speed and voltage, \
             and none answered. With the key off most modules do not. Nothing is assumed from \
             that silence - the safety checks below are evaluated on what was actually read.",
            candidates.len()
        ))
    }

    /// Write a setting, from wherever its module answers.
    ///
    /// The switch is done out here rather than inside, because the write has
    /// several ways to stop early — a refusal, a gate that will not open, bytes
    /// that come back wrong — and an adapter left on another bus by any one of
    /// them would break every unrelated request afterwards.
    fn apply_change_inner(
        &mut self,
        permit: &Authorization,
        feature_id: &str,
        desired: crate::config::DesiredValue,
    ) -> AimResult<Payload> {
        let module = self
            .decoders
            .features
            .get(feature_id)
            .and_then(|f| f.mapping.as_ref().and_then(|m| m.as_data_identifier()))
            .map(|t| t.module);

        let home = match &module {
            Some(address) => self.reach_module(address),
            None => None,
        };
        let outcome = self.apply_change_on_its_bus(permit, feature_id, desired);
        self.restore_bus(home);

        // Recorded as what it is: bytes written and read back.
        //
        // Deliberately `Observed` and never `Established`. A module accepting a
        // value and reporting it back says the write landed; it says nothing
        // about whether the vehicle behaves differently. Measured on a 2019
        // F-250: four bytes written, all four read back correctly, latched
        // through an ignition cycle, and the mirrors did not move. Only a
        // person looking at the vehicle can close that gap, and recording this
        // as established would have written down the opposite of what happened.
        //
        // Only for a write that read back as asked. A record that moved to
        // something else has changed too, and "written and read back as asked"
        // is not what happened to it.
        if let Ok(payload) = &outcome {
            let verified =
                payload.data.as_ref().and_then(|d| d["verified"].as_bool()).unwrap_or(false);
            if verified {
                let before = payload.data.as_ref().and_then(|d| d["before"].as_str()).unwrap_or("");
                let after = payload.data.as_ref().and_then(|d| d["after"].as_str()).unwrap_or("");
                let module = module.clone().unwrap_or_default();
                self.learned(
                    &format!("feature.{feature_id}.written"),
                    aim_session::FindingOutcome::Observed,
                    format!(
                        "The bytes behind {feature_id} were written on module {module} and read \
                         back as asked. Whether the vehicle behaves differently is not recorded \
                         here."
                    ),
                    format!("Written {before} -> {after} and read back immediately."),
                );
            }
        }

        outcome
    }

    fn apply_change_on_its_bus(
        &mut self,
        permit: &Authorization,
        feature_id: &str,
        desired: crate::config::DesiredValue,
    ) -> AimResult<Payload> {
        // 1. The plan, recomputed now rather than trusted from the preview.
        let plan_payload = self.preview_inner(feature_id, desired)?;
        let plan: crate::config::ChangePlan =
            plan_payload.data.clone().and_then(|v| serde_json::from_value(v).ok()).ok_or_else(
                || AimError::new(ErrorCode::Internal, "could not re-evaluate the change plan"),
            )?;
        if !plan.can_apply {
            let failed: Vec<&str> =
                plan.checks.iter().filter(|c| !c.passed).map(|c| c.id.as_str()).collect();
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                format!(
                    "this change cannot be applied right now; failed checks: {}",
                    failed.join(", ")
                ),
            )
            .with_details(serde_json::to_value(&plan).unwrap_or(serde_json::Value::Null)));
        }

        // 2. The mapping, which must be executable.
        //
        // Whether it has been verified was settled by the plan: a mapping
        // nobody has verified gets this far only as the experiment the plan
        // describes, on a cosmetic or convenience setting whose module was
        // measured accepting writes.
        //
        // Copied out rather than borrowed: everything below needs `self`
        // mutably to talk to the adapter, and the catalogue entry is only
        // needed for these two facts.
        let (target, verification) = {
            let feature = self.decoders.features.get(feature_id).ok_or_else(|| {
                AimError::new(ErrorCode::NotFound, format!("no feature {feature_id}"))
            })?;
            let target =
                feature.mapping.as_ref().and_then(|m| m.as_data_identifier()).ok_or_else(|| {
                    AimError::new(
                        ErrorCode::PreconditionFailed,
                        "this feature has no mapping that can be executed. Nobody has recorded \
                         which data identifier and bits hold this setting on this vehicle, and \
                         this app will not guess at one.",
                    )
                })?;
            (target, feature.verification)
        };
        let want_on = matches!(desired, crate::config::DesiredValue::On);
        let addr = RequestTarget::Physical(target.module.clone());
        let budget = Duration::from_millis(2000);
        // Where this module answers from, when a scan has established it. A
        // record that comes back from anywhere else is not this module's.
        let responder = self.response_address_for(&target.module);

        // 3. An extended session. Most modules refuse writes in the default
        //    session, and a refusal here costs nothing.
        let session = aim_protocols::UdsRequest::diagnostic_session_control(0x03).to_bytes();
        let _ = self.adapter.request_pdu(&session, &addr, budget);

        // 4. Read the record as it stands.
        let read = aim_protocols::UdsRequest::read_data_by_identifier(target.did).to_bytes();
        let before = self.read_did(&read, &addr, budget, target.did, responder.as_deref())?;
        let before_state = target.current(&before);

        let after_bytes = target
            .apply(&before, want_on)
            .map_err(|e| AimError::new(ErrorCode::PreconditionFailed, e))?;

        // Already correct. Reporting this as a no-op is more honest than
        // writing identical bytes and calling it a change.
        if after_bytes == before {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "feature_id": feature_id,
                    "changed": false,
                    "reason": "already_set",
                    "before": aim_types::hex(&before),
                    "state": before_state,
                })),
                warnings: vec![Warning::info(
                    "already_set",
                    "This setting is already what you asked for. Nothing was written.",
                )],
                ..Default::default()
            });
        }

        // 5. Write the whole record back. This is the one request in the
        //    function that changes anything, and the only one the adapter asks
        //    to see the authorization for.
        let write = aim_protocols::UdsRequest::write_data_by_identifier(target.did, &after_bytes)
            .to_bytes();
        let reply = match self.adapter.send_changing(permit, &write, &addr, budget) {
            Ok(replies) => WriteReply::of(&replies, target.did, responder.as_deref()),
            // Refused before it left: not authorised for this, an adapter that
            // cannot send a record this long, a link that is not up. Nothing
            // reached the vehicle, and that is a definite answer.
            Err(e)
                if matches!(
                    e.code,
                    ErrorCode::OperationNotAllowed
                        | ErrorCode::AdapterRejectedCommand
                        | ErrorCode::NoActiveSession
                ) =>
            {
                return Err(e)
            }
            // It may have left. Whether it arrived is not something an error
            // from the link can say.
            Err(_) => WriteReply::NoAnswer,
        };
        let details = |outcome: &str, read_back: Option<&[u8]>| {
            serde_json::json!({
                "module": target.module,
                "did": format!("{:04X}", target.did),
                "outcome": outcome,
                "write_reply": reply.code(),
                "before": aim_types::hex(&before),
                "bytes_offered": aim_types::hex(&after_bytes),
                "read_back": read_back.map(aim_types::hex),
            })
        };

        if let WriteReply::Refused(nrc) = &reply {
            self.record_write(feature_id, &target, &before, &after_bytes, &reply, None, "refused");
            // Why it refused is the whole point. A module that says
            // `securityAccessDenied` has told us something completely
            // different from one that says `requestOutOfRange`, and reporting
            // both as "did not accept the write" throws away the only useful
            // part of the answer - which is what this project built
            // `RefusalKind` to stop happening.
            let kind = nrc.refusal();
            // A refused write is exactly where the specific condition matters
            // most: "put the gearbox in park" is a thing somebody can do, and
            // "conditions not correct" is not.
            let fix = nrc.what_to_change();
            let detail = match fix {
                Some(fix) => format!("{}: {} {fix}", nrc.description(), kind.explain()),
                None => format!("{}: {}", nrc.description(), kind.explain()),
            };
            let mut extra = details("refused", None);
            extra["refused_because"] = serde_json::json!(kind.code());
            // The instruction, separate from the classification, so an
            // interface can put it where somebody will act on it.
            extra["what_to_change"] = serde_json::json!(fix);
            return Err(AimError::new(
                ErrorCode::VehicleNotResponding,
                format!(
                    "the module did not accept the write. It refused with {detail} Nothing about \
                     the earlier read suggests the setting changed, but verify it before assuming \
                     so."
                ),
            )
            .with_details(extra));
        }

        // 6. Read it back. A write is not believed until it is seen, and a
        //    write whose answer never arrived is not disbelieved until it is
        //    seen either.
        //
        //    A module that said "working on it" and one whose answer was lost
        //    have both been reported here as not accepting the write, on a
        //    record that had in fact changed. The answer to the write says
        //    what the module said. Only the record says what happened.
        let heard = matches!(reply, WriteReply::Accepted);
        let mut verify: Option<Vec<u8>> = None;
        for attempt in 0..READ_BACK_ATTEMPTS {
            if attempt > 0 || !heard {
                std::thread::sleep(READ_BACK_PAUSE);
            }
            let Ok(record) = self.read_did(&read, &addr, budget, target.did, responder.as_deref())
            else {
                continue;
            };
            let settled = record == after_bytes || heard;
            verify = Some(record);
            if settled {
                break;
            }
        }

        let outcome = match &verify {
            Some(record) if *record == after_bytes => "verified",
            Some(record) if *record == before => "not_applied",
            Some(_) => "changed_unexpectedly",
            None => "unknown",
        };
        self.record_write(
            feature_id,
            &target,
            &before,
            &after_bytes,
            &reply,
            verify.as_deref(),
            outcome,
        );

        let Some(verify) = verify else {
            // Nothing can be said about the setting, so nothing is. Not that
            // it changed, and not that it did not.
            let said = match reply {
                WriteReply::Accepted => "The module accepted the write",
                WriteReply::Pending => {
                    "The module said it was still working on the write when the adapter stopped \
                     listening"
                }
                _ => "The write was sent and no answer to it arrived",
            };
            return Err(AimError::new(
                ErrorCode::NoData,
                format!(
                    "{said}, and the setting could not be read afterwards. Whether it changed is \
                     not known. Read the setting again before doing anything else, and do not \
                     assume either way."
                ),
            )
            .with_details(details("unknown", None)));
        };
        if outcome == "not_applied" && !heard {
            return Err(AimError::new(
                ErrorCode::VehicleNotResponding,
                format!(
                    "the module did not accept the write. {} The setting was read afterwards and \
                     is exactly as it was, so nothing was written.",
                    match reply {
                        WriteReply::Pending =>
                            "It said it was still working on it and never said it had finished.",
                        _ =>
                            "It did not answer the write at all, which is different from \
                              refusing it.",
                    }
                ),
            )
            .with_details(details("not_applied", Some(&verify))));
        }

        let now_state = target.current(&verify);
        let verified = outcome == "verified";

        let mut warnings = Vec::new();
        match outcome {
            "not_applied" => warnings.push(Warning::caution(
                "write_not_verified",
                "The module accepted the write and the setting reads back exactly as it was \
                 before. Nothing changed.",
            )),
            "changed_unexpectedly" => warnings.push(Warning::caution(
                "write_not_verified",
                "The record now holds something that is neither what was there before nor what \
                 was written. The setting is not known to be either on or off: check the vehicle, \
                 and read the setting again, before trying anything else.",
            )),
            _ => {}
        }
        if verified && !heard {
            warnings.push(Warning::info(
                "write_reply_not_heard",
                "The module's own answer to the write did not arrive. The setting was read \
                 afterwards and holds what was written, so the write took effect.",
            ));
        }
        if verification != aim_types::VerificationStatus::Verified {
            warnings.push(Warning::caution(
                "mapping_unverified",
                "This mapping has not been verified against a known-good tool on this model.",
            ));
        }
        // The thing that nearly read as a failed write, and the reason this is
        // said on every successful one.
        //
        // Measured on a 2019 F-250 (2026-09-11): the module accepted the write,
        // the read-back returned the new value, nothing reverted — and the dash
        // menu still showed the old setting. Every machine-checkable signal
        // said it had worked and the vehicle behaved as though it had not. It
        // took an ignition cycle for the module to latch the configuration.
        //
        // Somebody who checks the menu straight afterwards, sees no change and
        // concludes the mapping is wrong has been misled by this app's own
        // silence. A write is not finished when the bytes come back; it is
        // finished when the vehicle acts on it.
        if verified {
            warnings.push(Warning::info(
                "cycle_the_key_to_see_it",
                "The module has the new value. Many modules only act on a configuration change \
                 at power-up, so turn the ignition off, wait a few seconds and turn it back on \
                 before checking. Until then the vehicle may well still behave the old way, and \
                 that is expected rather than a sign the write failed.",
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "feature_id": feature_id,
                // Whether the record is different now, which is not the same
                // question as whether it is what was asked for.
                "changed": verify != before,
                "verified": verified,
                "outcome": outcome,
                "write_reply": reply.code(),
                "module": target.module,
                "did": format!("{:04X}", target.did),
                "before": aim_types::hex(&before),
                "after": aim_types::hex(&verify),
                "state_before": before_state,
                "state_after": now_state,
                // Said in the data as well as the warnings, so an interface can
                // put it next to the result rather than in a list of caveats.
                "cycle_ignition_to_apply": verified,
            })),
            warnings,
            ..Default::default()
        })
    }

    /// Put what became of one write in the flight recorder, as one event.
    #[allow(clippy::too_many_arguments)]
    fn record_write(
        &self,
        feature_id: &str,
        target: &aim_decoders::features::DataIdentifierTarget,
        before: &[u8],
        intended: &[u8],
        reply: &WriteReply,
        read_back: Option<&[u8]>,
        outcome: &str,
    ) {
        let _ = self.store.append_event(
            &self.session.id,
            EventKind::ConfigWrite {
                feature_id: feature_id.to_string(),
                module: target.module.clone(),
                did: format!("{:04X}", target.did),
                before: aim_types::hex(before),
                intended: aim_types::hex(intended),
                reply: reply.code().to_string(),
                read_back: read_back.map(aim_types::hex),
                outcome: outcome.to_string(),
            },
        );
    }

    /// The address a module answers from, when a scan in this session has
    /// established one for the address it is asked at. The primary bus is
    /// preferred when a gateway exposes the module on both, as it is by
    /// [`Self::module_key_for_feature`].
    fn response_address_for(&self, request_address: &str) -> Option<String> {
        let mut candidates: Vec<Module> = self
            .store
            .modules(&self.session.id)
            .ok()?
            .into_iter()
            .filter(|m| {
                m.request_address
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(request_address))
            })
            .collect();
        candidates.sort_by_key(|m| match VehicleBus::of_module_key(&m.module_key) {
            VehicleBus::Primary => 0,
            VehicleBus::Secondary => 1,
        });
        candidates.into_iter().next().map(|m| m.address)
    }

    /// Send a ReadDataByIdentifier and return the record without its header.
    ///
    /// `from` is where the answer has to come from, when that is known. A
    /// record with the right identifier from a different module is a different
    /// module's record.
    fn read_did(
        &mut self,
        request: &[u8],
        addr: &RequestTarget,
        budget: Duration,
        did: u16,
        from: Option<&str>,
    ) -> AimResult<Vec<u8>> {
        let replies = self.adapter.request_pdu(request, addr, budget)?;
        let expected = aim_protocols::UdsService::ReadDataByIdentifier.response_id();
        for m in replies {
            if from.is_some_and(|a| !m.address.eq_ignore_ascii_case(a)) {
                continue;
            }
            // Positive response: 0x62, then the echoed DID, then the record.
            if m.payload.first() == Some(&expected) && m.payload.len() >= 3 {
                let echoed = u16::from_be_bytes([m.payload[1], m.payload[2]]);
                if echoed == did {
                    return Ok(m.payload[3..].to_vec());
                }
            }
        }
        Err(AimError::new(
            ErrorCode::NoData,
            format!("the module did not return data identifier {did:04X}"),
        ))
    }

    /// Walk the supported-PID mask chain, caching the result for the session.
    fn enumerate_supported(&mut self, module: &Module) -> AimResult<Vec<u8>> {
        if let Some(cached) = self.supported_pids.get(&module.module_key) {
            return Ok(cached.clone());
        }
        let mut found: BTreeSet<u8> = BTreeSet::new();
        let mut base: u8 = 0x00;
        loop {
            let request = ObdRequest::current_data(base);
            let (message, _) = match self.request_module(module, &request) {
                Ok(v) => v,
                // A module that does not answer this mask simply supports
                // nothing above it. That is an answer, not a failure — unless
                // it is the very first mask, which every module must answer.
                Err(e) if base == 0x00 => return Err(e),
                Err(_) => break,
            };
            let payload = Self::payload_of(&message, &request)?;
            let pids = decode_supported_pids(base, &payload)?;
            found.insert(base);
            found.extend(pids.iter().copied());

            let next = base.wrapping_add(0x20);
            if next > base && pids.contains(&next) {
                base = next;
            } else {
                break;
            }
        }
        let list: Vec<u8> = found.into_iter().collect();
        self.supported_pids.insert(module.module_key.clone(), list.clone());
        let hex = list.iter().map(|p| format!("{p:02X}")).collect::<Vec<_>>().join(", ");
        self.learned(
            &format!("module.{}.supported_pids", module.module_key),
            aim_session::FindingOutcome::Observed,
            format!("{} supports mode 01 PIDs {}.", module.module_key, hex),
            "Read from the module's supported-PID bitmasks.",
        );
        Ok(list)
    }

    /// Read stored, pending and permanent DTCs.
    ///
    /// `module_key` of `None` reads every discovered module.
    pub fn read_dtcs(&mut self, module_key: Option<&str>, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("read_dtcs", initiator, serde_json::json!({ "module": module_key }));
        let outcome = self
            .authorize(capabilities::READ_DTCS, initiator)
            .and_then(|_| self.read_dtcs_inner(module_key));
        self.finish("read_dtcs", capabilities::READ_DTCS, t0, outcome)
    }

    fn read_dtcs_inner(&mut self, module_key: Option<&str>) -> AimResult<Payload> {
        self.require_usable()?;
        let modules = match module_key {
            Some(k) => vec![self.module_by_key(k)?],
            None => {
                let all = self.store.modules(&self.session.id)?;
                if all.is_empty() {
                    return Err(AimError::not_found(
                        "no modules discovered yet; run scan_modules first",
                    ));
                }
                all
            }
        };

        let mut reports: Vec<DtcReport> = Vec::new();
        let mut warnings = Vec::new();
        let mut evidence = None;

        for module in &modules {
            // A module that does not speak OBD-II is asked in the language it
            // does speak.
            //
            // Services 03, 07 and 0A are emissions services. A body module owes
            // them nothing and answers none of them, so asking produced an
            // empty list — and an empty list of fault codes does not read as
            // "wrong question", it reads as "this module is fine".
            //
            // Measured on a 2019 F-250 on 2026-09-12: this path reported zero
            // codes for the driver door module while another tool reading the
            // same module over UDS found B1C09 stored. That zero was then used
            // as evidence in a diagnosis. Nothing about the module was wrong;
            // the question was.
            if !VehicleBus::of_module_key(&module.module_key).answers_obd2() {
                match self.uds_dtcs_for(module) {
                    Ok(UdsFaultRead { reports: mut found, not_faults, evidence: ev, cut_off }) => {
                        warnings.extend(Self::not_faults_warning(&module.module_key, not_faults));
                        if let Some(cut_off) = cut_off {
                            warnings.push(Warning::caution("fault_list_cut_off", cut_off));
                        }
                        if evidence.is_none() {
                            evidence = ev;
                        }
                        found.iter().try_for_each(|r| self.record_dtc_read(module, r))?;
                        reports.append(&mut found);
                    }
                    Err(e) => warnings.push(Warning::caution(
                        "module_did_not_report_codes",
                        format!(
                            "{} did not answer a UDS request for its fault codes ({}). That is \
                             not the same as having none.",
                            module.module_key, e.message
                        ),
                    )),
                }
                continue;
            }

            // The primary bus is not only emissions modules, so the bus cannot
            // make this decision on its own; the module's answers make it.
            //
            // A gateway forwards body modules onto the legislated wires. The
            // full scan finds them there by address sweep and reads their faults
            // with UDS; this path asked them services 03, 07 and 0A, got silence
            // three times, and reported an empty list. In the simulator that is
            // the module at 768 with a wheel speed fault failing right now; on a
            // 2019 F-250 it is the body controller at 72E.
            //
            // So the OBD-II services are asked first — an emissions module
            // answers them, and they are the only way to see permanent codes —
            // and a module that answers none of them is asked over UDS instead.
            let mut unanswered = Vec::new();
            let mut answered_any = false;
            for status in [DtcStatus::Confirmed, DtcStatus::Pending, DtcStatus::Permanent] {
                let service = match status {
                    DtcStatus::Confirmed => Service::StoredDtcs,
                    DtcStatus::Pending => Service::PendingDtcs,
                    DtcStatus::Permanent => Service::PermanentDtcs,
                };
                let request = ObdRequest::bare(service);
                let reply = self.request_module(module, &request).and_then(|(message, ev)| {
                    Self::payload_of(&message, &request).map(|p| (p, ev))
                });
                let (payload, ev) = match reply {
                    Ok(v) => v,
                    // A module that ignores one DTC service is common and is
                    // reported, not treated as "no codes". So is one that
                    // refuses it: a module that is not an emissions module owes
                    // these services nothing, and a refusal from it must not
                    // abort the read of every other module.
                    Err(e) if matches!(e.code, ErrorCode::NoData | ErrorCode::NegativeResponse) => {
                        let what = match e.code {
                            ErrorCode::NegativeResponse => format!("refused ({})", e.message),
                            _ => String::from("did not answer"),
                        };
                        unanswered.push(Warning::info(
                            "dtc_service_unanswered",
                            format!(
                                "{} {what} service {:02X} ({})",
                                module.module_key,
                                service.id(),
                                status.as_str()
                            ),
                        ));
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                answered_any = true;
                evidence = ev.or(evidence);

                let (code_bytes, claimed) = strip_dtc_count(&payload);
                let codes = decode_dtc_list(code_bytes)?;
                if let Some(claimed) = claimed {
                    if claimed as usize != codes.len() {
                        warnings.push(Warning::caution(
                            "dtc_count_mismatch",
                            format!(
                                "{} claimed {claimed} {} codes but reported {}",
                                module.module_key,
                                status.as_str(),
                                codes.len()
                            ),
                        ));
                    }
                }

                for code in codes {
                    let info = self.decoders.dtcs.describe(&code)?;
                    if info.description.is_none() {
                        warnings.push(Warning::caution(
                            "dtc_not_in_catalog",
                            Self::unknown_dtc_next_steps(&code, &module.module_key, &info),
                        ));
                    }
                    let placed = self.decoders.parts.place_dtc(&code, info.system, info.is_generic);
                    let report = DtcReport {
                        code,
                        status,
                        module: module.module_key.clone(),
                        description: info.description,
                        structural_summary: info.structural_summary,
                        failure_type: None,
                        failing_now: None,
                        warning_lamp: None,
                        verification: info.verification,
                        is_generic: info.is_generic,
                        region: placed.region,
                        part: placed.part,
                    };
                    self.record_dtc_read(module, &report)?;
                    reports.push(report);
                }
            }

            if answered_any {
                warnings.append(&mut unanswered);
                continue;
            }

            // Not one OBD-II fault service answered. That is a module in the
            // wrong language, not a module with nothing to say.
            match self.uds_dtcs_for(module) {
                Ok(UdsFaultRead { reports: mut found, not_faults, evidence: ev, cut_off }) => {
                    warnings.extend(Self::not_faults_warning(&module.module_key, not_faults));
                    if let Some(cut_off) = cut_off {
                        warnings.push(Warning::caution("fault_list_cut_off", cut_off));
                    }
                    if evidence.is_none() {
                        evidence = ev;
                    }
                    found.iter().try_for_each(|r| self.record_dtc_read(module, r))?;
                    reports.append(&mut found);
                    // The three "did not answer" notes are dropped here: they
                    // were true, and next to codes from the same module they
                    // read as a partial read, which this was not.
                    warnings.push(Warning::info(
                        "dtc_read_over_uds",
                        format!(
                            "{} answered none of the OBD-II fault services (03, 07, 0A), so its \
                             codes were read with UDS 0x19 instead. UDS reports confirmed and \
                             pending codes; it has no separate permanent list.",
                            module.module_key
                        ),
                    ));
                }
                Err(e) => {
                    warnings.append(&mut unanswered);
                    warnings.push(Warning::caution(
                        "module_did_not_report_codes",
                        format!(
                            "{} answered none of the OBD-II fault services, and asking over UDS \
                             failed too ({}). Its codes were not read. That is not the same as \
                             having none.",
                            module.module_key, e.message
                        ),
                    ));
                }
            }
        }

        let confirmed = reports.iter().filter(|r| r.status == DtcStatus::Confirmed).count();
        Ok(Payload {
            data: Some(serde_json::json!({
                "dtcs": reports,
                "confirmed_count": confirmed,
                "modules_read": modules.iter().map(|m| &m.module_key).collect::<Vec<_>>(),
            })),
            warnings,
            evidence,
            module: module_key.map(|k| k.to_string()),
            ..Default::default()
        })
    }

    /// Read freeze frame `frame` from a module.
    pub fn read_freeze_frame(
        &mut self,
        module_key: &str,
        frame: u8,
        initiator: &str,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_freeze_frame",
            initiator,
            serde_json::json!({ "module": module_key, "frame": frame }),
        );
        let outcome = self
            .authorize(capabilities::READ_FREEZE_FRAME, initiator)
            .and_then(|_| self.freeze_frame_inner(module_key, frame));
        self.finish("read_freeze_frame", capabilities::READ_FREEZE_FRAME, t0, outcome)
    }

    fn freeze_frame_inner(&mut self, module_key: &str, frame: u8) -> AimResult<Payload> {
        self.require_usable()?;
        let module = self.module_by_key(module_key)?;

        // PID 02 of a freeze frame is the code that caused it. Without it,
        // there is no frame to read.
        let dtc_request = ObdRequest::freeze_frame(0x02, frame);
        let (message, evidence) = match self.request_module(&module, &dtc_request) {
            Ok(v) => v,
            // A module with no frame stored may say nothing at all. That is
            // the ordinary state of a vehicle without an emissions fault, and
            // it is an answer, not a failure to communicate.
            Err(e) if e.code == ErrorCode::NoData => {
                return Ok(Self::no_freeze_frame(module_key, frame, None))
            }
            Err(e) => return Err(e),
        };
        let payload = Self::payload_of(&message, &dtc_request)?;
        // Payload is <frame> <dtc hi> <dtc lo>.
        if payload.len() < 3 {
            return Err(AimError::new(
                ErrorCode::DecoderInputInvalid,
                format!(
                    "freeze frame {frame} DTC response was {} bytes, expected 3",
                    payload.len()
                ),
            ));
        }
        // SAE J1979: a causing code of 0000 means no frame is stored. Reading
        // on would decode whatever the module returns for an empty frame as if
        // it were the conditions of a fault, under the code P0000.
        if payload[1] == 0 && payload[2] == 0 {
            return Ok(Self::no_freeze_frame(module_key, frame, evidence));
        }
        let cause = aim_protocols::decode_dtc(payload[1], payload[2]);
        let info = self.decoders.dtcs.describe(&cause)?;

        let supported = self.enumerate_supported(&module).unwrap_or_default();
        let mut values = Vec::new();
        let mut warnings = Vec::new();
        for pid in FREEZE_FRAME_PIDS {
            if !supported.contains(&pid) {
                continue;
            }
            let request = ObdRequest::freeze_frame(pid, frame);
            let (message, ev) = match self.request_module(&module, &request) {
                Ok(v) => v,
                Err(e) if e.code == ErrorCode::NoData => continue,
                Err(e) => return Err(e),
            };
            let payload = match Self::payload_of(&message, &request) {
                Ok(p) => p,
                Err(e) => {
                    warnings.push(Warning::info(
                        "freeze_frame_pid_unreadable",
                        format!("PID {pid:02X}: {}", e.message),
                    ));
                    continue;
                }
            };
            // Skip the echoed frame number to reach the data.
            let data = &payload[1..];
            match self.decoders.pids.decode(0x01, pid, data, now()) {
                Ok(decoded) => {
                    for mut v in decoded {
                        if let Some(e) = ev {
                            v.provenance = v.provenance.clone().with_evidence_ref(e);
                        }
                        values.push(v);
                    }
                }
                Err(e) => warnings.push(Warning::info(
                    "freeze_frame_pid_undecodable",
                    format!("PID {pid:02X}: {}", e.message),
                )),
            }
        }

        // A freeze frame is a snapshot from the past. It is deliberately not
        // written to `measurements`, which is a time series of live readings —
        // mixing the two would put a stale sample on a live graph.
        Ok(Payload {
            values,
            data: Some(serde_json::json!({
                "module": module_key,
                "frame": frame,
                "stored": true,
                "dtc": cause,
                "dtc_description": info.description,
                "dtc_verification": info.verification,
            })),
            warnings,
            evidence,
            module: Some(module_key.to_string()),
        })
    }

    /// What reading a freeze frame returns when none is stored.
    fn no_freeze_frame(module_key: &str, frame: u8, evidence: Option<i64>) -> Payload {
        Payload {
            data: Some(serde_json::json!({
                "module": module_key,
                "frame": frame,
                "stored": false,
                "dtc": null,
                "dtc_description": null,
                "dtc_verification": null,
            })),
            warnings: vec![Warning::info(
                "no_freeze_frame_stored",
                format!(
                    "{module_key} holds no freeze frame {frame}. A module stores one when it \
                     records an emissions fault, so with no such fault there is nothing to show; \
                     clearing codes also erases it."
                ),
            )],
            evidence,
            module: Some(module_key.to_string()),
            ..Default::default()
        }
    }

    /// Read one signal by its id (`engine_rpm`) or PID (`0x0C`, `12`).
    pub fn read_pid(&mut self, module_key: &str, signal: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_pid",
            initiator,
            serde_json::json!({ "module": module_key, "signal": signal }),
        );
        let outcome = self.authorize(capabilities::READ_PID, initiator).and_then(|_| {
            let module = self.module_by_key(module_key)?;
            let pid = self.resolve_signal(signal)?;
            let (values, evidence) = self.sample(&module, pid)?;
            Ok(Payload {
                values,
                data: Some(serde_json::json!({
                    "module": module_key,
                    "pid": pid,
                    "hex": format!("{pid:02X}"),
                })),
                evidence,
                module: Some(module_key.to_string()),
                ..Default::default()
            })
        });
        self.finish("read_pid", capabilities::READ_PID, t0, outcome)
    }

    /// Read several signals as one sample.
    ///
    /// Each is a separate request: ELM327-class adapters support multi-PID
    /// requests inconsistently, and a clone that silently truncates one would
    /// produce readings attributed to the wrong signal.
    pub fn read_live_data(
        &mut self,
        module_key: &str,
        signals: &[String],
        initiator: &str,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_live_data",
            initiator,
            serde_json::json!({ "module": module_key, "signals": signals }),
        );
        let outcome = self
            .authorize(capabilities::READ_LIVE_DATA, initiator)
            .and_then(|_| self.live_data_inner(module_key, signals));
        self.finish("read_live_data", capabilities::READ_LIVE_DATA, t0, outcome)
    }

    fn live_data_inner(&mut self, module_key: &str, signals: &[String]) -> AimResult<Payload> {
        self.require_usable()?;
        if signals.is_empty() {
            return Err(AimError::bad_request("read_live_data needs at least one signal"));
        }
        let module = self.module_by_key(module_key)?;
        let mut values = Vec::new();
        let mut warnings = Vec::new();
        let mut evidence = None;

        // A wedged bus must not be hammered for the rest of the sample.
        //
        // The same mistake as the service 06 sweep, in a worse place: this runs
        // on a timer. One bus error used to become a warning and the loop
        // carried straight on to the next signal, so an unhappy link got a
        // fresh burst of requests every interval and never recovered, while the
        // graph kept drawing whichever signals still answered. Stopping the
        // sample gives the bus a gap and makes the problem visible.
        let mut bus_errors = 0usize;
        let mut skipped = Vec::new();

        let mut given_up = Vec::new();

        // A signal this module carries on another PID is read from there, and
        // the reply says which was read for which. The module is asked for
        // its list only when something wanted could be elsewhere.
        if signals.iter().any(|s| !self.decoders.pids.stand_ins_for(s).is_empty()) {
            self.learn_supported_pids(module_key);
        }
        let mut read_instead = serde_json::Map::new();

        for wanted in signals {
            let on_module = self.signal_on_module(module_key, wanted);
            let signal = &on_module;
            if bus_errors >= 2 {
                skipped.push(wanted.clone());
                continue;
            }
            // A parameter that has timed out repeatedly is not going to start
            // answering. Deliberately *not* recorded as unsupported: a timeout
            // is not a negative response, and the vehicle never said no.
            let key = format!("{}:{signal}", module.module_key);
            if self.signal_timeouts.get(&key).copied().unwrap_or(0) >= SIGNAL_TIMEOUT_STRIKES {
                given_up.push(signal.clone());
                continue;
            }
            let pid = match self.resolve_signal(signal) {
                Ok(p) => p,
                Err(e) => {
                    warnings.push(Warning::caution(
                        "unknown_signal",
                        format!("{signal:?}: {}", e.message),
                    ));
                    continue;
                }
            };
            match self.sample(&module, pid) {
                Ok((mut decoded, ev)) => {
                    evidence = ev.or(evidence);
                    if signal != wanted {
                        let verification = decoded
                            .iter()
                            .find(|v| &v.signal_id == signal)
                            .map_or(aim_types::VerificationStatus::Unverified, |v| {
                                v.provenance.verification
                            });
                        warnings.push(self.stand_in_note(module_key, wanted, signal, verification));
                        read_instead.insert(wanted.clone(), serde_json::json!(signal));
                    }
                    values.append(&mut decoded);
                    // It answered, so whatever went wrong before has passed.
                    self.signal_timeouts.remove(&key);
                }
                Err(e) => {
                    if matches!(e.code, ErrorCode::AdapterError | ErrorCode::VehicleNotResponding) {
                        bus_errors += 1;
                    }
                    if e.code == ErrorCode::TransportTimeout {
                        *self.signal_timeouts.entry(key).or_insert(0) += 1;
                    }
                    warnings.push(Warning::caution(
                        "signal_unavailable",
                        format!("{signal}: {}", e.message),
                    ));
                }
            }
        }

        if !given_up.is_empty() {
            warnings.push(Warning::info(
                "signal_stopped_being_asked",
                format!(
                    "{} signal{} stopped being asked for after timing out {SIGNAL_TIMEOUT_STRIKES} \
                     times in a row ({}). This is not the vehicle saying it does not support \
                     them - it never answered either way. Reconnect to try again.",
                    given_up.len(),
                    if given_up.len() == 1 { "" } else { "s" },
                    given_up.join(", ")
                ),
            ));
        }

        if !skipped.is_empty() {
            warnings.push(Warning::caution(
                "sample_cut_short",
                format!(
                    "the bus returned errors, so {} signal{} were not asked for this time \
                     ({}). The values shown are real; the missing ones were skipped rather \
                     than retried into an unhappy bus.",
                    skipped.len(),
                    if skipped.len() == 1 { "" } else { "s" },
                    skipped.join(", ")
                ),
            ));
        }

        // A sample where nothing at all could be read is a failure, not an
        // empty success: a live-data graph must never silently flatline.
        if values.is_empty() {
            return Err(AimError::no_data(format!(
                "none of the {} requested signals could be read",
                signals.len()
            )));
        }

        Ok(Payload {
            values,
            data: Some(serde_json::json!({
                "module": module_key,
                "requested": signals,
                "read_instead": read_instead,
            })),
            warnings,
            evidence,
            module: Some(module_key.to_string()),
        })
    }

    /// Find every module on the bus, and read its faults.
    ///
    /// This is the difference between a code reader and a scan tool, and it
    /// needs no manufacturer secrets to do.
    ///
    /// Service 03 — everything this app used before — is legislated *emissions*
    /// diagnostics. It reaches the engine and transmission controllers and
    /// nothing else, which is why a scan of a vehicle with a dead airbag
    /// module, a faulty wheel speed sensor and a failing body controller comes
    /// back clean. Those modules are on the same wires, answering the same way;
    /// nobody was asking them.
    ///
    /// UDS `ReadDTCInformation` (0x19) asks them. It is ISO 14229, a public
    /// standard, and it works identically on every manufacturer — the parts of
    /// UDS that are proprietary are the data identifiers and the security
    /// algorithms, neither of which this needs.
    ///
    /// Two steps:
    ///
    /// 1. **Discovery.** `TesterPresent` (0x3E 0x00) to each address in the
    ///    diagnostic range. It is the most inert request in the protocol — a
    ///    keep-alive that does nothing — and anything that answers it is a
    ///    module that exists. Which address it *replies* on is recorded rather
    ///    than assumed, because the request-plus-eight convention holds for the
    ///    legislated range and is only a convention elsewhere.
    /// 2. **Fault memory.** `0x19 0x02 0xFF` to each module that answered.
    pub fn scan_all_modules(&mut self, initiator: &str) -> ToolResult {
        self.scan_modules_reaching(Reach::Everything, initiator)
    }

    /// Read the faults of every module this vehicle is already known to have,
    /// without searching for others.
    ///
    /// Searching is nearly all of a full scan. Measured on a 2019 F-250 through
    /// an OBDLink MX+ over Bluetooth (2026-12-23): 164 s, of which about 100
    /// went on some 460 addresses where nothing lives, and 30 on asking 31
    /// modules for part numbers. The modules and their part numbers are the
    /// same next week.
    ///
    /// It gives way to a full search by itself: when fewer modules are on record
    /// than `expected`, which is how many the last complete checkup had answer;
    /// and on the bus concerned, when nothing is known there or when more than
    /// a quarter of what is known does not answer. A checkup can be on record
    /// without the visit it came from, and then the only modules known are the
    /// few that every visit finds. `nothing_on_second_bus` is for a caller that knows a search
    /// of the second bus has been made and found it empty; otherwise a second
    /// bus with nothing on record is searched, because the last visit may have
    /// been with an adapter that could not reach it.
    pub fn scan_known_modules(
        &mut self,
        expected: usize,
        nothing_on_second_bus: bool,
        initiator: &str,
    ) -> ToolResult {
        let on_record: usize = [VehicleBus::Primary, VehicleBus::Secondary]
            .into_iter()
            .map(|bus| self.known_addresses_on(bus).len())
            .sum();
        let reach = match on_record >= expected.max(1) {
            true => Reach::Known { nothing_on_second_bus },
            false => Reach::Everything,
        };
        self.scan_modules_reaching(reach, initiator)
    }

    fn scan_modules_reaching(&mut self, reach: Reach, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        let arguments = serde_json::json!({ "reach": reach.as_str() });
        self.record_invocation("scan_all_modules", initiator, arguments);

        // The assistant is handed a scan that is already here. A person who
        // presses the button is asking for a new one, and gets it.
        let reusable = self
            .last_full_scan
            .as_ref()
            .filter(|s| {
                InitiatorKind::of(initiator) == InitiatorKind::Agent
                    && s.age() < FULL_SCAN_STAYS_FRESH
            })
            .cloned();
        if let Some(prior) = reusable {
            let minutes = prior.age().as_secs() / 60;
            let who = if InitiatorKind::of(&prior.by) == InitiatorKind::Agent {
                "the assistant"
            } else {
                "the person"
            };
            let outcome = self.authorize(capabilities::SCAN_ALL_MODULES, initiator).map(|_| {
                let mut warnings = prior.result.warnings.clone();
                warnings.push(Warning::info(
                    "full_scan_reused",
                    format!(
                        "This is the full scan {who} ran {} in this session, not a new one: \
                         nothing was asked of the vehicle again. It is everything a new scan \
                         would report unless something has changed on the vehicle since.",
                        match minutes {
                            0 => String::from("less than a minute ago"),
                            1 => String::from("a minute ago"),
                            n => format!("{n} minutes ago"),
                        }
                    ),
                ));
                Payload {
                    values: prior.result.values.clone(),
                    data: prior.result.data.clone(),
                    warnings,
                    evidence: prior.result.raw_evidence_ref,
                    module: None,
                }
            });
            return self.finish("scan_all_modules", capabilities::SCAN_ALL_MODULES, t0, outcome);
        }

        self.monitor.begin();
        let outcome = self
            .authorize(capabilities::SCAN_ALL_MODULES, initiator)
            .and_then(|_| self.scan_all_inner(reach));
        let stopped = self.monitor.stop_requested();
        self.monitor.finish();
        let result = self.finish("scan_all_modules", capabilities::SCAN_ALL_MODULES, t0, outcome);
        // One that was stopped is not handed on as a scan of the whole car.
        if result.success && !stopped {
            self.last_full_scan = Some(FinishedScan {
                result: result.clone(),
                by: initiator.to_string(),
                taken: Instant::now(),
            });
        }
        result
    }

    /// The last full scan this session finished, if there is one. Asks the
    /// vehicle nothing.
    pub fn last_full_scan(&self) -> Option<&FinishedScan> {
        self.last_full_scan.as_ref()
    }

    /// Everything that answers on the bus currently selected, or everything
    /// known to be there.
    fn scan_all_on_current_bus(&mut self, reach: Reach) -> AimResult<Payload> {
        self.require_usable()?;
        let budget = self.adapter.capabilities().discovery_budget();

        let mut found = Vec::new();
        let mut warnings = Vec::new();
        let probe = aim_protocols::UdsRequest::tester_present(false).to_bytes();

        // Addressed the way this vehicle is actually addressed. Sweeping
        // 11-bit identifiers on a 29-bit vehicle reaches nothing and reports it
        // as an empty vehicle.
        let mut addresses = scan_addresses(self.adapter.protocol());

        // Ask the modules this vehicle is already known to have, first.
        //
        // A blind sweep spends nearly all of its time waiting out silence: an
        // address with nothing on it costs the whole deadline, and 255 of them
        // at 250 ms is over a minute before anything appears on screen. The
        // modules already in this session answer in milliseconds, and their
        // addresses are the only ones we have evidence for.
        //
        // So they go first — the result starts filling immediately — and then
        // they come *out* of the sweep, which no longer re-probes addresses it
        // has an answer for. Measured on a 2019 F-250 with thirty-one recorded
        // modules that is thirty-one fewer blind probes and a scan that shows
        // its first module inside a second rather than after a minute.
        //
        // A known module that does not answer is left in the sweep rather than
        // dropped. Modules doze, and "we asked once and it was quiet" is not
        // evidence that something has been removed from the vehicle.
        let known_addresses = self.known_addresses_on(self.adapter.current_bus());
        let mut only_known = reach != Reach::Everything && !known_addresses.is_empty();
        self.monitor
            .looking_at(known_addresses.len() + if only_known { 0 } else { addresses.len() });
        for (request_addr, response_addr) in &known_addresses {
            if self.monitor.stop_requested() {
                return Err(scan_was_stopped());
            }
            self.monitor.asked_one();
            let target = RequestTarget::Physical(request_addr.clone());
            // As a probe and not a request: a refusal comes from somebody.
            // Three of this truck's modules answer `7F 3E 12`, and its gateway,
            // asked as a request, was reported as not there.
            let answered = match self.adapter.probe_pdu(&probe, &target, budget.read) {
                Ok(replies) => replies.iter().any(|m| &m.address == response_addr),
                Err(e) if e.code == ErrorCode::TransportDisconnected => return Err(e),
                Err(_) => false,
            };
            if answered {
                found.push((request_addr.clone(), response_addr.clone()));
                self.monitor.found_one();
                addresses.retain(|a| a != request_addr);
            }
        }
        tracing::info!(
            known = known_addresses.len(),
            confirmed = found.len(),
            remaining = addresses.len(),
            "confirmed the modules already on record before sweeping"
        );

        // The first way of asking works on this bus. That is what the second is
        // tried for, and on a car whose modules are all on record the search
        // finding nobody new used to be taken for its failing: every address
        // was then asked again, for nothing.
        let first_probe_works = !found.is_empty();

        // Known, and quiet when asked. Asked once more, because modules doze.
        // Many of them quiet is a different thing: the car is half asleep, or
        // it is not the car it was, and then the search is worth its time.
        let mut quiet: Vec<(String, String)> =
            known_addresses.iter().filter(|k| !found.contains(k)).cloned().collect();
        for (request_addr, response_addr) in std::mem::take(&mut quiet) {
            if self.monitor.stop_requested() {
                return Err(scan_was_stopped());
            }
            let target = RequestTarget::Physical(request_addr.clone());
            match self.adapter.probe_pdu(&fallback_probe(), &target, budget.read) {
                Ok(replies) if replies.iter().any(|m| m.address == response_addr) => {
                    self.monitor.found_one();
                    addresses.retain(|a| *a != request_addr);
                    found.push((request_addr, response_addr));
                }
                Err(e) if e.code == ErrorCode::TransportDisconnected => return Err(e),
                _ => quiet.push((request_addr, response_addr)),
            }
        }
        if only_known {
            only_known = quiet.len() * 4 <= known_addresses.len();
            if only_known {
                addresses.clear();
            } else {
                tracing::info!(
                    quiet = quiet.len(),
                    known = known_addresses.len(),
                    "too many known modules are quiet; searching the bus"
                );
                self.monitor.looking_at(known_addresses.len() + addresses.len());
            }
        }

        // Calibrate the deadline against a module already known to be there.
        //
        // The discovery budget is derived from measured OBD-II throughput, and
        // a UDS request is not an OBD-II request. Measured on a 2019 F-250: the
        // engine controller answers a PID in 22 ms and did not answer session
        // control inside the 90 ms that produced, so a sweep at that deadline
        // reported a truck with no modules while `read_pid` on one of them was
        // returning engine speed.
        //
        // Asking a known module how long it actually takes turns that from a
        // constant somebody has to tune into a measurement.
        let (probe_budget, calibrated_with) = match addresses.is_empty() {
            // Nothing left to search, so nothing to time.
            true => (budget.read, None),
            false => self.calibrate_probe_budget(),
        };
        if let Some(ms) = calibrated_with {
            warnings.push(Warning::info(
                "discovery_deadline_measured",
                format!(
                    "A module known to be present needed {ms} ms to answer a discovery probe, so \
                     the sweep waits that long at each address. This vehicle's modules are \
                     slower to answer diagnostic requests than to answer emissions PIDs."
                ),
            ));
        }

        // What the sweep itself has to beat. Without this the second probe type
        // would never be tried on a vehicle that has been scanned before: the
        // pass above leaves `found` non-empty, and the old test for "did this
        // sweep reach anything" was "is `found` non-empty".
        let confirmed_from_record = found.len();

        // Set when the bus turned out not to carry requests at all. Asking
        // again with the other probe would be asking the same dead wires.
        let mut bus_carries_nothing = false;

        for (attempt, probe) in [(0usize, probe.clone()), (1, fallback_probe())].into_iter() {
            if addresses.is_empty() {
                break;
            }
            let mut answered = 0usize;
            let mut errored = 0usize;
            let mut silent = 0usize;
            let mut uncarried = 0usize;
            for addr in &addresses {
                if self.monitor.stop_requested() {
                    return Err(scan_was_stopped());
                }
                self.monitor.asked_one();
                let target = RequestTarget::Physical(addr.clone());
                let replies = match self.adapter.probe_pdu(&probe, &target, probe_budget) {
                    Ok(r) => r,
                    // A link that has genuinely fallen over should stop the
                    // sweep rather than produce 240 identical failures.
                    Err(e) if e.code == ErrorCode::TransportDisconnected => return Err(e),
                    Err(e) => {
                        errored += 1;
                        if bus_did_not_carry(&e) {
                            uncarried += 1;
                            if uncarried >= UNCARRIED_BEFORE_A_SWEEP_STOPS {
                                bus_carries_nothing = true;
                                break;
                            }
                        }
                        continue;
                    }
                };
                uncarried = 0;
                if replies.is_empty() {
                    silent += 1;
                }
                for m in replies {
                    answered += 1;
                    self.monitor.found_one();
                    found.push((addr.clone(), m.address.clone()));
                }
            }
            // A sweep that finds nothing is the failure worth diagnosing, and
            // "nothing answered" and "everything errored" are different
            // failures that look identical from outside.
            tracing::info!(
                sweep = attempt,
                probe = ?probe,
                budget_ms = probe_budget.as_millis(),
                answered,
                silent,
                errored,
                "discovery sweep finished"
            );
            if bus_carries_nothing {
                // With modules already found on this bus it was alive a
                // moment ago, and what stopped is the sweep, not the bus.
                if !found.is_empty() {
                    warnings.push(Warning::caution(
                        "sweep_cut_short",
                        "The adapter reported a bus error three times running partway through \
                         the address sweep, so the sweep stopped there. Modules at addresses \
                         it had not reached may be missing from this scan; run it again.",
                    ));
                }
                break;
            }
            if found.len() > confirmed_from_record || first_probe_works {
                if attempt == 1 {
                    warnings.push(Warning::info(
                        "discovery_used_the_fallback_probe",
                        "No module answered TesterPresent, so discovery asked again with \
                         DiagnosticSessionControl. Both are standard ways to ask a module \
                         whether it is there, and modules differ in which they answer.",
                    ));
                }
                break;
            }
        }

        if found.is_empty() && bus_carries_nothing {
            return Err(AimError::no_data(
                "the adapter could not send a request on this bus at all: nothing acknowledged \
                 the first few, so there is nothing on these wires at this bit rate",
            ));
        }
        if found.is_empty() {
            return Err(AimError::no_data(
                "no module answered on any diagnostic address, to either of the two standard \
                 ways of asking; the vehicle may be asleep, or this adapter may not reach the \
                 bus the modules are on",
            ));
        }

        // Read fault memory from each responder.
        let dtc_request = aim_protocols::UdsRequest::read_dtc_by_status_mask(0xFF).to_bytes();
        let mut modules = Vec::new();
        let mut total_faults = 0usize;
        let mut refused = 0usize;
        let mut not_faults_total = 0usize;
        // Counted by reason, so the scan can say what kind of wall it hit
        // rather than how many times it hit something.
        let mut refusals: std::collections::BTreeMap<aim_protocols::RefusalKind, usize> =
            std::collections::BTreeMap::new();

        self.monitor.reading(found.len());
        for (request_addr, response_addr) in &found {
            // The ones already read are real answers, so they are kept.
            if self.monitor.stop_requested() {
                break;
            }
            self.monitor.asked_one();
            let target = RequestTarget::Physical(request_addr.clone());
            let reply =
                self.adapter.request_pdu_keeping_partial(&dtc_request, &target, FAULT_MEMORY_READ);

            let outcome = match reply {
                Ok(messages) => match messages.into_iter().find(|m| &m.address == response_addr) {
                    Some(m) => {
                        let key = format!(
                            "{}_{}",
                            self.adapter.current_bus().key_prefix(),
                            response_addr
                        );
                        let mut outcome = self.decode_uds_dtcs(&m.payload, &key);
                        if let Some(cut) = m.cut_off {
                            self.saw_truncated_response = true;
                            self.record_cut_off(&key, cut);
                            outcome.cut_off = Some(cut_off_note(&key, cut, outcome.dtcs.len()));
                        }
                        outcome
                    }
                    None => DtcReadOutcome::refused(
                        String::from("did not answer the fault request"),
                        None,
                    ),
                },
                Err(e) => DtcReadOutcome::refused(e.message.clone(), None),
            };
            let DtcReadOutcome { dtcs, reports, not_faults, note, refusal, cut_off } = outcome;
            if let Some(cut_off) = &cut_off {
                warnings.push(Warning::caution("fault_list_cut_off", cut_off.clone()));
            }
            not_faults_total += not_faults;
            if note.is_some() {
                refused += 1;
            }
            if let Some(kind) = refusal {
                *refusals.entry(kind).or_insert(0usize) += 1;
            }
            total_faults += dtcs.len();
            let fault_count = dtcs.len();

            // A module that answered the full scan is a module that is present,
            // and it belongs in the session's module list like any other.
            // Without this it was discovered, reported, and then invisible to
            // everything that asks "is this module on this vehicle" - including
            // the check that guards a configuration write, which is exactly the
            // case the full scan exists to reach.
            let key = format!("{}_{}", self.adapter.current_bus().key_prefix(), response_addr);
            if let Some(kind) = refusal {
                self.learned(
                    &format!("module.{key}.refuses.read_dtc"),
                    aim_session::FindingOutcome::RuledOut,
                    format!("{key} refuses to report its faults ({}).", kind.code()),
                    note.clone().unwrap_or_default(),
                );
            }
            let mut record = self.keep_what_is_known(Module {
                id: aim_types::ModuleId::new(),
                session_id: self.session.id.clone(),
                module_key: key.clone(),
                // Learned by construction: the scan sent to this address and
                // this module answered. Outside the legislated block there is
                // no formula relating the two, so this is the only way to
                // know where to send anything later.
                request_address: Some(request_addr.clone()),
                // Described, never named. See below.
                name: format!("Module at {response_addr}"),
                address: response_addr.clone(),
                protocol: self.adapter.protocol(),
                identity: ModuleIdentity::default(),
                software_version: None,
                discovered_at: now(),
            });

            // What it said it was on an earlier visit, unless its software has
            // changed since: one question in place of eight.
            if only_known {
                self.recall_identity(&mut record, &target, budget.read);
            }

            // A module found by address is described by address until it says what it is.
            // The standard identification identifiers are that statement, read once per module.
            self.read_uds_identification(&mut record, &target, budget.read);

            let name = record.name.clone();
            if let Ok(stored) = self.store.upsert_module(&record) {
                let _ = self.store.append_event(
                    &self.session.id,
                    EventKind::ModuleDiscovered {
                        module_key: key.clone(),
                        address: response_addr.clone(),
                    },
                );
                // This is the one read that reaches every module, which makes
                // it the one a comparison between two visits most needs.
                for report in &reports {
                    self.record_dtc_read(&stored, report)?;
                }
            }

            // Described, never named. A module at 0x760 is "the module at 760"
            // until something it says identifies it — guessing that it is the
            // ABS controller because it usually is on some vehicles is exactly
            // the invention this project refuses. One that has said, through
            // service 09, keeps what it said.
            modules.push(serde_json::json!({
                // The name every other read knows this module by.
                "module_key": key,
                "request_address": request_addr,
                "address": response_addr,
                "name": name,
                "in_legislated_range": in_legislated_range(request_addr),
                "faults": dtcs,
                "fault_count": fault_count,
                "emissions_codes_read":
                    emissions_codes_read_by_sweep(self.adapter.current_bus(), request_addr),
                "note": note,
                "cut_off": cut_off,
            }));
        }

        warnings.extend(Self::not_faults_warning("the modules scanned", not_faults_total));
        warnings.extend(fault_list_warning(refused, found.len()));

        // One warning per distinct reason, carrying what it means. A count of
        // refusals tells a user nothing they can act on; "four modules have
        // fault memory and will not show it without manufacturer security"
        // tells them where they stand.
        for (kind, count) in &refusals {
            warnings
                .push(Warning::info(kind.code(), format!("{count} module(s): {}", kind.explain())));
        }
        warnings.push(Warning::info(
            "uds_scan_scope",
            "This reads the fault memory (UDS 0x19) of every module that answers on the \
             standard diagnostic addresses, not only the emissions ones. It does not ask the \
             emissions services a code reader uses (03, 07 and 0A), so the stored, pending and \
             permanent trouble codes of the engine and the other emissions modules are not in \
             this result: they are read separately, as trouble codes. For one of those modules \
             an empty list here is not a clean result. Codes outside the emissions system are \
             reported with their raw identifier when this build has no description for them.",
        ));

        // Said by name: a module that is quiet today and was here last week is
        // worth knowing about, and nothing else on the screen would show it.
        let quiet: Vec<serde_json::Value> = if only_known {
            let recorded = self
                .vehicle
                .as_ref()
                .and_then(|v| self.store.modules_for_vehicle(&v.id).ok())
                .unwrap_or_default();
            quiet
                .iter()
                .map(|(_, response_addr)| {
                    let key =
                        format!("{}_{}", self.adapter.current_bus().key_prefix(), response_addr);
                    let name =
                        recorded.iter().find(|m| m.module_key == key).map(|m| m.name.clone());
                    serde_json::json!({ "module_key": key, "name": name })
                })
                .collect()
        } else {
            Vec::new()
        };

        Ok(Payload {
            data: Some(serde_json::json!({
                "searched": !only_known,
                "quiet": quiet,
                "modules": modules,
                "module_count": modules.len(),
                "fault_count": total_faults,
                "addresses_probed": addresses.len() + known_addresses.len(),
                // Separated because they cost very different amounts of time,
                // and a scan that took a minute is worth being able to explain.
                "addresses_swept_blind": addresses.len(),
                "addresses_already_on_record": known_addresses.len(),
            })),
            warnings,
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    fn scan_all_inner(&mut self, reach: Reach) -> AimResult<Payload> {
        self.require_usable()?;
        let home = self.adapter.current_bus();
        let mut buses = vec![home];
        if self.adapter.capabilities().multiple_can_buses {
            for bus in [VehicleBus::Primary, VehicleBus::Secondary] {
                if bus != home {
                    buses.push(bus);
                }
            }
        }

        let mut all_modules = Vec::new();
        let mut total_module_count = 0usize;
        let mut total_fault_count = 0usize;
        let mut total_addresses_probed = 0usize;
        let mut total_addresses_swept_blind = 0usize;
        let mut total_addresses_already_on_record = 0usize;
        let mut all_warnings = Vec::new();
        let mut buses_summary = Vec::new();
        let mut all_quiet: Vec<serde_json::Value> = Vec::new();
        let mut searched_everywhere = true;

        for (nth, bus) in buses.iter().copied().enumerate() {
            // Searched before, and nobody was there.
            if reach == (Reach::Known { nothing_on_second_bus: true })
                && bus == VehicleBus::Secondary
                && self.known_addresses_on(bus).is_empty()
            {
                searched_everywhere = false;
                continue;
            }
            // Stopped on the bus before: what that one gave is kept.
            if self.monitor.stop_requested() && nth > 0 {
                break;
            }
            self.monitor.on_bus(nth + 1, buses.len());
            if self.adapter.current_bus() != bus {
                if let Err(e) = self.adapter.select_bus(bus) {
                    all_warnings.push(Warning::info(
                        "bus_unreachable",
                        format!("The adapter would not switch to the {} bus: {e}", bus.label()),
                    ));
                    continue;
                }
            }

            // Not `?`. An error here still has to leave the adapter on the bus
            // it was found on, or a failed scan would silently redirect every
            // request made afterwards.
            // A pre-CAN primary bus is read with the legislated services; a
            // second bus beside it is still CAN, and swept like any other.
            let legacy =
                bus == VehicleBus::Primary && legacy_wire(self.adapter.protocol()).is_some();
            let scanned =
                if legacy { self.scan_all_legacy() } else { self.scan_all_on_current_bus(reach) };
            let found = match scanned {
                Ok(found) => found,
                // Stopped while still looking for computers on this bus.
                Err(e) if e.code == ErrorCode::Cancelled => break,
                Err(e) => {
                    // Silence on a bus we went looking on is a finding, not a failure.
                    if nth > 0 && e.code == ErrorCode::NoData {
                        let identity = self.identity();
                        let for_this_make = identity
                            .candidates("make")
                            .into_iter()
                            .find_map(second_bus_note_for_make)
                            .unwrap_or_default();
                        all_warnings.push(Warning::info(
                            "second_bus_silent",
                            format!(
                                "Nothing answered on the {} bus. That can mean the vehicle has no \
                                 modules there, or that this adapter's connector is not wired to \
                                 the pins that bus uses — the two are indistinguishable from \
                                 here.{for_this_make}",
                                bus.label()
                            ),
                        ));
                        continue;
                    }
                    if self.adapter.current_bus() != home {
                        let _ = self.adapter.select_bus(home);
                    }
                    return Err(e);
                }
            };

            let data = found.data.clone().unwrap_or_else(|| serde_json::json!({}));
            // A legacy bus has no search to leave out.
            searched_everywhere &= data["searched"] != serde_json::json!(false);
            all_quiet.extend(data["quiet"].as_array().cloned().unwrap_or_default());
            total_module_count += data["module_count"].as_u64().unwrap_or(0) as usize;
            total_fault_count += data["fault_count"].as_u64().unwrap_or(0) as usize;
            total_addresses_probed += data["addresses_probed"].as_u64().unwrap_or(0) as usize;
            total_addresses_swept_blind +=
                data["addresses_swept_blind"].as_u64().unwrap_or(0) as usize;
            total_addresses_already_on_record +=
                data["addresses_already_on_record"].as_u64().unwrap_or(0) as usize;

            if let Some(modules) = data["modules"].as_array() {
                all_modules.extend(modules.clone());
            }

            buses_summary.push(serde_json::json!({
                "bus": bus.key_prefix(),
                "label": self.bus_label(bus),
                "modules": data["module_count"].as_u64().unwrap_or(0) as usize,
                "reached": true,
            }));

            // One warning per reason: both buses raise the same scope note.
            // How many fault lists were read is counted for the whole vehicle
            // below, not taken from whichever bus said it first.
            for warning in found.warnings {
                let per_bus_count =
                    matches!(warning.code.as_str(), FAULT_LISTS_UNREAD | FAULT_LISTS_PARTLY_READ);
                if !per_bus_count && !all_warnings.iter().any(|w: &Warning| w.code == warning.code)
                {
                    all_warnings.push(warning);
                }
            }
        }

        let unread = all_modules.iter().filter(|m| !m["note"].is_null()).count();
        all_warnings.extend(fault_list_warning(unread, all_modules.len()));

        // Back where we started, whatever happened. Everything after a scan
        // assumes the bus it was already talking to, and leaving the adapter
        // pointed somewhere else would make the next unrelated request fail in
        // a way nobody would connect to having run a scan.
        if self.adapter.current_bus() != home {
            if let Err(e) = self.adapter.select_bus(home) {
                tracing::warn!(error = %e, "cannot return to the original bus after a scan");
                all_warnings.push(Warning::serious(
                    "cannot_return_to_original_bus",
                    format!("Cannot return to the original bus: {e}"),
                ));
            }
        }

        let stopped = self.monitor.stop_requested();
        if stopped {
            all_warnings.push(Warning::caution(
                "scan_stopped",
                format!(
                    "The scan was stopped before every computer was asked. {} had been read by \
                     then; the rest were not checked.",
                    all_modules.len()
                ),
            ));
        }
        if !all_quiet.is_empty() {
            let names: Vec<String> = all_quiet
                .iter()
                .filter_map(|q| q["name"].as_str().or(q["module_key"].as_str()))
                .map(String::from)
                .collect();
            all_warnings.push(Warning::info(
                "known_modules_quiet",
                format!(
                    "{} answered on an earlier visit and did not this time: {}. A computer can be \
                     asleep. If it stays quiet, search for every computer again.",
                    if names.len() == 1 { "One computer" } else { "Some computers" },
                    names.join(", ")
                ),
            ));
        }
        if all_modules.is_empty() {
            return Err(if stopped {
                AimError::new(ErrorCode::Cancelled, "the scan was stopped before it read a module")
            } else {
                AimError::no_data("no module answered the discovery request on any bus")
            });
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "modules": all_modules,
                "module_count": total_module_count,
                "fault_count": total_fault_count,
                "addresses_probed": total_addresses_probed,
                "addresses_swept_blind": total_addresses_swept_blind,
                "addresses_already_on_record": total_addresses_already_on_record,
                "buses": buses_summary,
                "stopped": stopped,
                // Whether every address was tried, or only the ones known to
                // have somebody at them; and which of those said nothing.
                "searched": searched_everywhere,
                "quiet": all_quiet,
            })),
            warnings: all_warnings,
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    /// The full scan on a pre-CAN vehicle: the legislated fault lists of the
    /// modules that answer, which on such a bus is every module that can be
    /// asked.
    ///
    /// The sweep is CAN: it asks every CAN address with UDS. On a K-line or
    /// J1850 vehicle each of those requests goes nowhere, and the scan used to
    /// end in "no module answered on any diagnostic address" right after two
    /// modules had answered.
    fn scan_all_legacy(&mut self) -> AimResult<Payload> {
        let on_primary = |store: &SessionStore, session: &SessionId| -> AimResult<Vec<Module>> {
            Ok(store
                .modules(session)?
                .into_iter()
                .filter(|m| VehicleBus::of_module_key(&m.module_key) == VehicleBus::Primary)
                .collect())
        };
        if on_primary(&self.store, &self.session.id)?.is_empty() {
            self.scan_modules_inner()?;
        }
        let modules = on_primary(&self.store, &self.session.id)?;
        if modules.is_empty() {
            return Err(AimError::no_data("no module answered on the primary bus"));
        }
        let mut dtcs = Vec::new();
        let mut warnings: Vec<Warning> = Vec::new();
        let mut evidence = None;
        for m in &modules {
            let read = self.read_dtcs_inner(Some(&m.module_key))?;
            dtcs.extend(
                read.data.as_ref().and_then(|d| d["dtcs"].as_array().cloned()).unwrap_or_default(),
            );
            for w in read.warnings {
                if !warnings.iter().any(|seen| seen.code == w.code && seen.message == w.message) {
                    warnings.push(w);
                }
            }
            evidence = read.evidence.or(evidence);
        }
        let wire = self.bus_label(VehicleBus::Primary);

        let entries: Vec<serde_json::Value> = modules
            .iter()
            .map(|m| {
                // In the full scan's shape, from what the legislated services
                // say. They report stored, pending and permanent, and nothing
                // about whether a fault is failing right now or has asked for
                // the lamp, so neither is claimed.
                // One entry per code: a code that is both confirmed and
                // permanent is one fault reported by two services, not two.
                let mut by_code: Vec<(&serde_json::Value, Vec<&str>)> = Vec::new();
                for d in dtcs.iter().filter(|d| d["module"] == m.module_key.as_str()) {
                    let status = d["status"].as_str().unwrap_or_default();
                    match by_code.iter_mut().find(|(seen, _)| seen["code"] == d["code"]) {
                        Some((_, statuses)) => statuses.push(status),
                        None => by_code.push((d, vec![status])),
                    }
                }
                let faults: Vec<serde_json::Value> = by_code
                    .into_iter()
                    .map(|(d, statuses)| {
                        serde_json::json!({
                            "code": d["code"],
                            "base_code": d["code"],
                            "description": d["description"],
                            "structural_summary": d["structural_summary"],
                            // Two-byte codes have no failure type.
                            "failure_type": null,
                            "is_generic": d["is_generic"],
                            "region": d["region"],
                            "part": d["part"],
                            "status": 0,
                            "status_summary": format!(
                                "{}; whether it is failing right now is not reported on this \
                                 protocol",
                                statuses.join(", ")
                            ),
                            // Not reported, which is not "no".
                            "failing_now": null,
                            "confirmed": statuses.contains(&"confirmed"),
                            "warning_lamp": null,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "module_key": m.module_key,
                    "request_address": null,
                    "address": m.address,
                    "name": m.name,
                    "in_legislated_range": true,
                    "fault_count": faults.len(),
                    "faults": faults,
                    // The legislated services are how this path reads at all.
                    "emissions_codes_read": true,
                    "note": null,
                    "cut_off": null,
                })
            })
            .collect();
        let fault_count: usize =
            entries.iter().map(|e| e["fault_count"].as_u64().unwrap_or(0) as usize).sum();

        warnings.push(Warning::info(
            "full_scan_reaches_emissions_modules_only",
            format!(
                "This vehicle answers on {} over the {wire}, not CAN. Every module on it that a \
                 scan tool can ask is an emissions module, so the full scan read their stored, \
                 pending and permanent codes. Body and chassis modules on vehicles of this age \
                 talk in their manufacturer's own protocols, which this app does not speak.",
                self.adapter.protocol().label()
            ),
        ));
        Ok(Payload {
            data: Some(serde_json::json!({
                "modules": entries,
                "module_count": modules.len(),
                "fault_count": fault_count,
                "addresses_probed": 0,
                "addresses_swept_blind": 0,
                "addresses_already_on_record": 0,
                "buses": [{
                    "bus": VehicleBus::Primary.key_prefix(),
                    "label": wire,
                    "modules": modules.len(),
                    "reached": true,
                }],
            })),
            warnings,
            evidence,
            ..Default::default()
        })
    }

    /// Turn a `0x19 0x02` reply into described faults.
    ///
    /// Returns the note separately so a module that answered something other
    /// than a positive response is reported as such rather than as "no faults",
    /// which are very different things to a person deciding whether to worry.
    /// Measure what one module supports. Reads only.
    pub fn probe_module_capabilities(&mut self, module_key: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "probe_module_capabilities",
            initiator,
            serde_json::json!({ "module": module_key }),
        );
        let outcome = self
            .authorize(capabilities::PROBE_MODULE_CAPABILITIES, initiator)
            .and_then(|_| self.probe_capabilities_inner(module_key));
        self.finish(
            "probe_module_capabilities",
            capabilities::PROBE_MODULE_CAPABILITIES,
            t0,
            outcome,
        )
    }

    /// Ask a module what it has, rather than reasoning about what it probably
    /// has.
    ///
    /// Everything here is a read. The result is a map of this module's actual
    /// surface — which identifiers exist, which sessions it grants, whether it
    /// implements security at all — measured on the vehicle in front of us.
    ///
    /// The programming session (0x02) is deliberately never requested. Entering
    /// it can stop a module behaving normally until it is power-cycled, and
    /// nothing in this build needs it. "We did not ask" is a better answer than
    /// a stalled module in somebody's driveway.
    fn probe_capabilities_inner(&mut self, module_key: &str) -> AimResult<Payload> {
        self.require_usable()?;
        self.require_can("A capability probe")?;
        let module = self.module_by_key(module_key)?;
        // Modules are recorded by the address they answered on; a request goes
        // to the matching request address.
        let addr = Self::request_target(&module)?;

        // On the module's own bus. Measured on a 2019 F-250 (2026-09-28): every
        // second-bus module probed from the primary bus reported no identifiers
        // at all, after about 110 seconds of silence each.
        let home = match &addr {
            RequestTarget::Physical(a) => self.reach_module(a),
            RequestTarget::Functional => None,
        };
        let outcome = self.probe_capabilities_on_its_bus(module_key, &module, &addr);
        self.restore_bus(home);
        outcome
    }

    fn probe_capabilities_on_its_bus(
        &mut self,
        module_key: &str,
        module: &Module,
        addr: &RequestTarget,
    ) -> AimResult<Payload> {
        let budget = Duration::from_millis(1500);
        let mut warnings = Vec::new();

        // 1. Which sessions this module grants.
        let mut sessions = Vec::new();
        for (id, name) in [(0x01u8, "default"), (0x03u8, "extended")] {
            let request = aim_protocols::UdsRequest::diagnostic_session_control(id).to_bytes();
            let granted = match self.adapter.request_pdu(&request, addr, budget) {
                Ok(replies) => Self::first_uds_outcome(&replies),
                Err(e) => UdsOutcome::NoAnswer(e.message),
            };
            sessions.push(serde_json::json!({
                "session": name,
                "sub_function": format!("{id:02X}"),
                "granted": granted.is_positive(),
                "refused_because": granted.refusal_code(),
                "detail": granted.detail(),
            }));
        }

        // 2. Whether security is implemented at all.
        //
        // Requesting a seed changes nothing — the module either offers one or
        // says it will not. This does not attempt a key, and this build has no
        // manufacturer key algorithm to attempt one with. What it establishes
        // is whether `securityAccessDenied` elsewhere is a real lock on this
        // module or a red herring.
        let seed_request = aim_protocols::UdsRequest::security_access_request_seed(0x01).to_bytes();
        let seed = match self.adapter.request_pdu(&seed_request, addr, budget) {
            Ok(replies) => Self::first_uds_outcome(&replies),
            Err(e) => UdsOutcome::NoAnswer(e.message),
        };
        let security = serde_json::json!({
            "implements_security_access": seed.is_positive(),
            "refused_because": seed.refusal_code(),
            "detail": seed.detail(),
            "note": "A seed was requested and nothing was sent back. This build has no \
                     manufacturer key algorithm and does not attempt one.",
        });

        // 3. Every range worth asking about.
        // Skipped only when every make proposed for this vehicle is another
        // manufacturer's: one candidate that is a Ford is reason to ask.
        let identity = self.identity();
        let makes = identity.candidates("make");
        let not_a_ford = (!makes.is_empty() && !makes.iter().any(|m| make_has_as_built(m)))
            .then(|| makes.join(" / "));
        let mut identifiers = Vec::new();
        let mut ranges_probed = Vec::new();
        for (start, end, purpose) in DID_SWEEP_RANGES {
            if let Some(make) = not_a_ford.as_deref() {
                if start == FORD_CONFIGURATION {
                    let why = format!(
                        "{start:04X}-{end:04X} is where Ford keeps configuration, and this \
                         vehicle is a {make}, so it was not asked. That says nothing about \
                         whether this module has configuration; only that it is not kept where \
                         Ford keeps it."
                    );
                    ranges_probed.push(serde_json::json!({
                        "from": format!("{start:04X}"),
                        "to": format!("{end:04X}"),
                        "purpose": purpose,
                        "found": 0,
                        "skipped_because": why,
                    }));
                    warnings.push(Warning::info("ford_range_not_swept", why));
                    continue;
                }
            }
            let mut strikes = 0usize;
            let mut found_here = 0usize;
            let mut stopped_at = None;
            for did in start..=end {
                let request = aim_protocols::UdsRequest::read_data_by_identifier(did).to_bytes();
                let outcome = match self.adapter.request_pdu(&request, addr, budget) {
                    Ok(replies) => {
                        strikes = 0;
                        Self::first_uds_outcome(&replies)
                    }
                    Err(e) => {
                        strikes += 1;
                        UdsOutcome::NoAnswer(e.message)
                    }
                };
                // A module that has stopped answering is not a module full of
                // absent identifiers, and asking it another hundred times says
                // nothing. Counted per range, so one quiet range does not
                // abandon the ones after it.
                if strikes >= SIGNAL_TIMEOUT_STRIKES {
                    stopped_at = Some(did);
                    break;
                }
                if let UdsOutcome::Positive(payload) = &outcome {
                    // 0x62, echoed DID, then the record.
                    let record = payload.get(3..).unwrap_or(&[]);
                    found_here += 1;
                    let text = Self::printable_ascii(record);
                    // Keep what the module said about itself rather than only
                    // reporting it. This is the sweep's most durable product:
                    // the screen it lands on is transient, but "this module
                    // answered F188 with this" is how a mapping is later judged
                    // to be about this vehicle or a different one.
                    if let Some(text) = &text {
                        self.identification
                            .entry(module_key.to_string())
                            .or_default()
                            .insert(did, text.clone());
                    }
                    identifiers.push(serde_json::json!({
                        "did": format!("{did:04X}"),
                        "range": purpose,
                        "length": record.len(),
                        "bytes":
                            record.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "),
                        "text": text,
                    }));
                }
            }
            ranges_probed.push(serde_json::json!({
                "from": format!("{start:04X}"),
                "to": format!("{end:04X}"),
                "purpose": purpose,
                "found": found_here,
                "stopped_early_at": stopped_at.map(|d| format!("{d:04X}")),
            }));
            if let Some(did) = stopped_at {
                warnings.push(Warning::info(
                    "identifier_range_stopped_early",
                    format!(
                        "{purpose}: stopped at {did:04X} after {SIGNAL_TIMEOUT_STRIKES} \
                         consecutive silences. What is listed for this range was measured; what \
                         is missing was not asked."
                    ),
                ));
            }
        }

        // Leave the module as it was found. An extended session lapses on its
        // own, but waiting for a timeout is not the same as putting it back.
        let restore = aim_protocols::UdsRequest::diagnostic_session_control(0x01).to_bytes();
        let _ = self.adapter.request_pdu(&restore, addr, budget);

        warnings.push(Warning::info(
            "probe_is_read_only",
            "Nothing was written. Sessions were opened and closed, a security seed was \
             requested and discarded, and identifiers were read.",
        ));

        Ok(Payload {
            data: Some(serde_json::json!({
                "module": module_key,
                "address": module.address,
                "sessions": sessions,
                "security": security,
                "identifiers": identifiers,
                "identifier_count": identifiers.len(),
                "ranges_probed": ranges_probed,
            })),
            warnings,
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    /// Turn an uncatalogued code into the next thing that can be measured.
    ///
    /// "No description for U0284" ends a session. Working out the undocumented
    /// parts is the whole point of this application, so stopping at the edge of
    /// the catalogue is a strange place to stop.
    ///
    /// Every suggestion here is something this build can actually do and that
    /// produces a *measurement*. None of them is a guess at what the code
    /// means: a manufacturer-specific code has no generic meaning, and the
    /// structural decoding below is all that can be said without inventing one.
    fn unknown_dtc_next_steps(
        code: &str,
        module_key: &str,
        info: &aim_decoders::DtcInfo,
    ) -> String {
        let origin = if info.is_generic {
            "It is a generic code, so it should have a standard meaning; this build's catalogue \
             simply does not carry it."
        } else {
            "It is manufacturer-specific, which means no generic catalogue defines it. Its \
             meaning comes from the carmaker, and this build will not guess one."
        };
        format!(
            "{code} has no description in the generic SAE catalog. What is known structurally: \
             {}. {origin} What can be measured next: read the freeze frame from {module_key} to \
             see the conditions recorded when it set; run probe_module_capabilities on \
             {module_key} to see what that module can be asked; and compare against a capture \
             from when the vehicle was behaving, which shows what changed rather than what the \
             code is called.",
            info.structural_summary
        )
    }

    /// Find a deadline a module that is definitely there can actually meet.
    ///
    /// Tries progressively longer deadlines against
    /// a module already discovered in this session. Returns the deadline to
    /// sweep with, and how long the module needed when that was longer than the
    /// derived budget.
    ///
    /// Falls back to the derived budget when there is nothing to calibrate
    /// against or nothing answers: an uncalibrated sweep is still worth running,
    /// and a slow sweep of the whole range on a vehicle that will not answer
    /// anything is worse than a quick one.
    fn calibrate_probe_budget(&mut self) -> (Duration, Option<u128>) {
        // Every module we could address, not merely the first one recorded.
        //
        // Taking the first was a bug with a nasty shape: a successful scan adds
        // body and chassis modules to the session, `from_response_address` only
        // derives a request address for the legislated block, and so the first
        // module in the list became one it could not address. Calibration then
        // bailed, the sweep ran at the uncalibrated deadline, and found nothing.
        // The first successful scan poisoned every scan after it — which is
        // exactly the "worked once and never again" this was reported as.
        // A few candidates, engine-side first — not every module on the vehicle.
        //
        // Calibration asks a module it knows is present whether it can answer
        // inside a deadline. Two probes each, three deadlines, two probe types.
        // Against six modules that is cheap. Against the thirty-one a two-bus
        // truck now reports it is up to three hundred and seventy-two requests
        // before the scan has started, and on a 2019 F-250 with the engine off
        // it spent thirty-five seconds doing exactly that and then reported
        // that nothing answered consistently.
        //
        // Engine-side modules first because they are awake whenever the key is
        // on. Body modules doze, and a dozing module teaches nothing about how
        // long a deadline should be.
        const MAX_CALIBRATION_CANDIDATES: usize = 4;

        // Only modules on the bus being swept. A module on the other bus is
        // not here to answer, so asking it measures nothing about this one:
        // on a 2023 Honda Odyssey the engine and transmission were asked
        // twenty-four times each on pins that carry nothing.
        let bus = self.adapter.current_bus();
        let all: Vec<Module> = self.store.modules(&self.session.id).unwrap_or_default();
        let known: Vec<(String, RequestTarget)> = all
            .into_iter()
            .filter(|m| VehicleBus::of_module_key(&m.module_key) == bus)
            .filter_map(|m| Self::request_target(&m).ok().map(|t| (m.module_key.clone(), t)))
            .take(MAX_CALIBRATION_CANDIDATES)
            .collect();
        if known.is_empty() {
            // Nothing to calibrate against - a full scan run before anything
            // else. Still not `derived`: that figure is measured OBD-II
            // throughput, and this sweep speaks UDS. 88 ms of it found nothing
            // on a truck that answers at 250 ms.
            return (CANDIDATES[0], None);
        }

        // Deliberately does not try `derived`. That number comes from measured
        // OBD-II throughput, and a UDS request is not an OBD-II request:
        // measured on a 2019 F-250, the engine controller answered a PID in
        // 22 ms and needed far longer for session control. Worse, `derived` sat
        // right on the edge — the module beat it once, the sweep was calibrated
        // to it, and the next scan of the same truck found nothing. A deadline
        // that works one time in two is worse than one that is simply too long.
        //
        // Capped at a second: past that the sweep costs more time than the
        // information is worth, and something else is wrong.
        const CANDIDATES: [Duration; 3] =
            [Duration::from_millis(250), Duration::from_millis(600), Duration::from_millis(1000)];
        // Twice in a row, because a single answer inside a deadline does not
        // establish that the deadline is enough.
        const CONSECUTIVE: usize = 2;

        for probe in [aim_protocols::UdsRequest::tester_present(false).to_bytes(), fallback_probe()]
        {
            for budget in CANDIDATES {
                // Any known module answering consistently is enough. Modules
                // differ in which probe they answer and how fast, so requiring
                // one particular module to cooperate makes calibration fail for
                // reasons that have nothing to do with the deadline.
                for (module_key, target) in &known {
                    let consistent = (0..CONSECUTIVE).all(|_| {
                        self.adapter
                            .request_pdu(&probe, target, budget)
                            .map(|r| !r.is_empty())
                            .unwrap_or(false)
                    });
                    tracing::info!(
                        against = %module_key,
                        budget_ms = budget.as_millis(),
                        consistent,
                        "calibrating the discovery deadline"
                    );
                    if consistent {
                        return (budget, Some(budget.as_millis()));
                    }
                }
            }
        }
        tracing::warn!(
            candidates = known.len(),
            "no deadline produced a consistent answer from any module known to be present"
        );
        // Nothing answered consistently at any deadline.
        //
        // This used to take the longest candidate, reasoning that a module
        // known to be present had just failed the shorter ones. That reasoning
        // is wrong when calibration fails for a reason that has nothing to do
        // with speed — and it usually does. An engine controller does not
        // answer TesterPresent outside an open session, so the probe comes back
        // empty at every deadline and the scan concludes the vehicle is slow.
        //
        // The cost of being wrong is asymmetric and large. A sweep is 256
        // addresses per bus and most of them are empty, so the budget is paid
        // in full on almost every one: a second each is eight minutes on a
        // two-bus truck, a quarter-second is two.
        //
        // 250 ms is not a guess. Measured on a 2019 F-250 on 2026-09-12: a
        // hand sweep of that vehicle's secondary bus at a 128 ms adapter
        // timeout found all twenty-nine modules, none of them missed.
        (CANDIDATES[0], None)
    }

    /// Find out whether a module accepts writes, without writing anything.
    ///
    /// The question this answers cannot be answered by reading: a module that
    /// refuses `SecurityAccess` may still accept `WriteDataByIdentifier` in the
    /// extended session, and the only thing that knows is the module.
    ///
    /// So it is asked to write to an identifier **it has already said it does
    /// not have**, and the refusal is read:
    ///
    /// * `requestOutOfRange` — the write was processed and rejected for the
    ///   identifier. Writes are open here.
    /// * `securityAccessDenied` — security is checked first. Writes are locked.
    ///
    /// # Why nothing can land
    ///
    /// The identifier is verified absent immediately before, in this session,
    /// on this module. If the read succeeds — if the identifier turns out to
    /// exist — this refuses rather than writing to it. That check is the whole
    /// safety argument and it is why this cannot be folded into a helper that
    /// takes a caller-supplied identifier.
    pub fn probe_write_gate(
        &mut self,
        module_key: &str,
        initiator: &str,
        approval: Option<HumanApproval>,
    ) -> ToolResult {
        let subject = crate::approvals::probe(module_key);
        self.probe_write_gate_about(module_key, &subject, initiator, approval)
    }

    /// The probe, under an approval for `subject`: the module itself, or the
    /// setting whose change this is the first half of.
    fn probe_write_gate_about(
        &mut self,
        module_key: &str,
        subject: &str,
        initiator: &str,
        approval: Option<HumanApproval>,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "probe_write_gate",
            initiator,
            serde_json::json!({
                "module": module_key,
                "approval_presented": approval.is_some(),
            }),
        );
        let outcome = self
            .authorize_change(capabilities::PROBE_WRITE_GATE, initiator, subject, approval)
            .and_then(|permit| self.probe_write_gate_inner(&permit, module_key));
        self.finish("probe_write_gate", capabilities::PROBE_WRITE_GATE, t0, outcome)
    }

    /// Request addresses whose write gate is known to be open — measured in
    /// this process, or measured before and remembered against this vehicle.
    ///
    /// # Why remembered counts
    ///
    /// A probe records its result in vehicle knowledge precisely so it survives
    /// a restart; the comment where it does so says as much. Nothing read it
    /// back. So every reconnect quietly blocked every write until somebody
    /// probed again, and on a 2019 F-250 on 2026-09-13 that cost a re-probe
    /// after each of three core restarts in one sitting.
    ///
    /// What a gate measures is a property of the module — whether it takes
    /// writes without a security handshake — not of the conversation, and the
    /// write it permits still needs a person to confirm it and still reads
    /// back. Only `Established` counts: a module that once gave no clear answer
    /// is not remembered as open.
    ///
    /// And only what this application measured. The same subject recorded by a
    /// person, through the API, is a statement that the gate is open, and a
    /// statement used to open it: a write to a setting nobody had verified went
    /// ahead on a sentence, with no probe ever sent.
    ///
    /// And only what **this device** measured. What another device found
    /// arrives by sync in a file from a cloud folder; it is shown, and a file
    /// does not get to open a module to writes. The cost is one probe on each
    /// device. See [`aim_session::SessionStore::measured_and_holding`].
    fn write_gates_known_open(&self) -> Vec<String> {
        let mut gates: std::collections::BTreeSet<String> = self.write_gate_open.clone();
        let holding = self
            .identity()
            .settled("vin")
            .and_then(|vin| self.store.measured_and_holding(vin).ok())
            .unwrap_or_default();
        for subject in holding {
            if let Some(address) =
                subject.strip_prefix("module.").and_then(|rest| rest.strip_suffix(".write_gate"))
            {
                gates.insert(address.to_string());
            }
        }
        gates.into_iter().collect()
    }

    /// Ask the module that owns a feature whether it accepts writes.
    ///
    /// The same probe as [`Self::probe_write_gate`], addressed by feature
    /// rather than by module — so the interface never has to translate "the
    /// double horn chirp" into "the module answering at 72E, requested at 726,
    /// on whichever bus reaches it". That translation already lives here, in
    /// the mapping, and a second copy of it in a screen is a second place for
    /// it to be wrong.
    ///
    /// Asking is the first half of changing the setting, so it runs under the
    /// approval for that change: the same feature and the same value, which is
    /// what the person was shown and what they confirmed.
    pub fn probe_write_gate_for_feature(
        &mut self,
        feature_id: &str,
        desired: crate::config::DesiredValue,
        initiator: &str,
        approval: Option<HumanApproval>,
    ) -> ToolResult {
        let key = self.module_key_for_feature(feature_id);
        match key {
            Ok(key) => {
                let subject = crate::approvals::change(feature_id, desired);
                self.probe_write_gate_about(&key, &subject, initiator, approval)
            }
            Err(e) => {
                let t0 = Instant::now();
                self.record_invocation(
                    "probe_write_gate",
                    initiator,
                    serde_json::json!({ "feature_id": feature_id }),
                );
                self.finish("probe_write_gate", capabilities::PROBE_WRITE_GATE, t0, Err(e))
            }
        }
    }

    /// Which recorded module a feature's mapping is addressed to.
    ///
    /// Matched on the request address the scan actually sent to, and the
    /// primary bus preferred when a gateway exposes the module on both — the
    /// same preference [`Self::bus_for_request_address`] uses to reach it.
    fn module_key_for_feature(&self, feature_id: &str) -> AimResult<String> {
        let target = self
            .decoders
            .features
            .get(feature_id)
            .and_then(|f| f.mapping.as_ref().and_then(|m| m.as_data_identifier()))
            .ok_or_else(|| {
                AimError::new(
                    ErrorCode::PreconditionFailed,
                    format!(
                        "{feature_id} has no mapping that names a module, so there is no module \
                         to ask"
                    ),
                )
            })?;
        let mut candidates: Vec<Module> = self
            .store
            .modules(&self.session.id)?
            .into_iter()
            .filter(|m| {
                m.request_address.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&target.module))
            })
            .collect();
        candidates.sort_by_key(|m| match VehicleBus::of_module_key(&m.module_key) {
            VehicleBus::Primary => 0,
            VehicleBus::Secondary => 1,
        });
        candidates.into_iter().next().map(|m| m.module_key).ok_or_else(|| {
            AimError::new(
                ErrorCode::PreconditionFailed,
                format!(
                    "the module this setting lives in (requested at {}) has not answered a scan \
                     in this session. Scan for modules first.",
                    target.module
                ),
            )
        })
    }

    fn probe_write_gate_inner(
        &mut self,
        permit: &Authorization,
        module_key: &str,
    ) -> AimResult<Payload> {
        self.require_usable()?;
        self.require_can("A write-gate probe")?;
        let module = self.module_by_key(module_key)?;
        let addr = Self::request_target(&module)?;
        let budget = Duration::from_millis(1500);

        // On the bus this module answers on, like every other path that talks
        // to one. Without it the probe asks a body module on the legislated bus
        // and reports a closed gate — which then refuses the write for a module
        // that would have accepted it, and looks like a security refusal rather
        // than a question asked down the wrong wire.
        let home = match &addr {
            RequestTarget::Physical(a) => self.reach_module(a),
            RequestTarget::Functional => None,
        };
        let outcome = self.probe_write_gate_on_its_bus(permit, module_key, &addr, budget);
        self.restore_bus(home);
        outcome
    }

    fn probe_write_gate_on_its_bus(
        &mut self,
        permit: &Authorization,
        module_key: &str,
        addr: &RequestTarget,
        budget: Duration,
    ) -> AimResult<Payload> {
        let addr = addr.clone();

        // Reserved by ISO 14229 and not used by any manufacturer for storage.
        // Chosen so that even a module that lies about not having it has
        // nothing meaningful behind it.
        const ABSENT_DID: u16 = 0xF1FE;

        // 1. Establish, now, that this module does not have it.
        let read = aim_protocols::UdsRequest::read_data_by_identifier(ABSENT_DID).to_bytes();
        let read_outcome =
            Self::first_uds_outcome(&self.adapter.request_pdu(&read, &addr, budget)?);
        if read_outcome.is_positive() {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                format!(
                    "{module_key} answered data identifier {ABSENT_DID:04X}, so it holds \
                     something. This probe only writes where nothing can land, and will not \
                     write here."
                ),
            ));
        }

        // 2. Put the module in the most capable session it will grant, because
        //    otherwise this measures the wrong thing. Most modules refuse
        //    writes in the default session as a matter of course, so probing
        //    there produces `wrong_session` whatever the module's real policy
        //    is - a foregone conclusion dressed up as a finding.
        let extended = aim_protocols::UdsRequest::diagnostic_session_control(0x03).to_bytes();
        let session_opened = match self.adapter.request_pdu(&extended, &addr, budget) {
            Ok(replies) => Self::first_uds_outcome(&replies).is_positive(),
            Err(_) => false,
        };

        // 3. Ask it to write there. It cannot succeed, and the refusal is the
        //    measurement.
        let write =
            aim_protocols::UdsRequest::write_data_by_identifier(ABSENT_DID, &[0x00]).to_bytes();
        let write_outcome =
            Self::first_uds_outcome(&self.adapter.send_changing(permit, &write, &addr, budget)?);

        // A positive response would mean the module accepted a write to an
        // identifier it had just denied having. Nothing was aimed anywhere real,
        // but the module is not behaving as described and that has to be said.
        if write_outcome.is_positive() {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "module": module_key,
                    "writes_accepted": true,
                    "conclusive": false,
                })),
                warnings: vec![Warning::caution(
                    "module_accepted_a_write_it_should_have_refused",
                    format!(
                        "{module_key} said it does not have identifier {ABSENT_DID:04X} and then \
                         accepted a write to it. Nothing was aimed at anything real, but this \
                         module does not answer the standard the way the standard describes, and \
                         nothing it says about writes should be relied on."
                    ),
                )],
                evidence: self.recorder.last_response_event(),
                ..Default::default()
            });
        }

        let refusal = match &write_outcome {
            UdsOutcome::Refused(nrc) => Some(nrc.refusal()),
            _ => None,
        };
        let writes_open = matches!(refusal, Some(aim_protocols::RefusalKind::NotPresent));
        if writes_open {
            // Recorded so a first write on this vehicle can be attempted. This
            // is evidence the module takes writes at all, and deliberately not
            // evidence that any particular write works - only a read-back
            // establishes that.
            if let RequestTarget::Physical(a) = &addr {
                self.write_gate_open.insert(a.clone());
            }
        }

        // And remembered past this process. The in-memory set above is lost on
        // every restart, which cost three separate retries in one session on a
        // truck: probe, restart for a code change, write refused because the
        // gate the module had already opened was forgotten.
        if let RequestTarget::Physical(a) = &addr {
            let (outcome, claim) = match refusal {
                Some(aim_protocols::RefusalKind::NotPresent) => (
                    aim_session::FindingOutcome::Established,
                    format!(
                        "The module at {a} accepts configuration writes without a security \
                         handshake."
                    ),
                ),
                Some(aim_protocols::RefusalKind::SecurityRequired) => (
                    aim_session::FindingOutcome::RuledOut,
                    format!(
                        "The module at {a} will not accept a write without a seed/key exchange \
                         this build does not have."
                    ),
                ),
                _ => (
                    aim_session::FindingOutcome::Observed,
                    format!(
                        "The module at {a} gave no clear answer about whether it takes writes."
                    ),
                ),
            };
            self.learned(
                &format!("module.{a}.write_gate"),
                outcome,
                claim,
                format!(
                    "Probed with identifier {ABSENT_DID:04X} after confirming it absent: the \
                     module's refusal was read for its reason rather than its existence."
                ),
            );
        }

        // On a vehicle listed as having a gateway, a lock or a silence is the
        // gateway's answer as much as the module's, and is reported as the
        // boundary. An open gate is reported too: it means this module is not
        // behind one, whatever the listing says.
        let gateway = self
            .gateway()
            .filter(|g| g.blocks(aim_decoders::gateways::GatedOperation::WriteConfiguration));
        let gateway_boundary = gateway.as_ref().and_then(|g| match refusal {
            Some(aim_protocols::RefusalKind::SecurityRequired) | None => Some(g.boundary()),
            _ => None,
        });
        let mut gateway_warnings = Vec::new();
        if let Some(boundary) = &gateway_boundary {
            gateway_warnings.push(Warning::caution("gateway_access_required", boundary.clone()));
        } else if let (Some(g), true) = (&gateway, writes_open) {
            gateway_warnings.push(Warning::info(
                "gateway_listed_but_writes_open",
                format!(
                    "This vehicle is listed as having a {}, and this module accepted the write \
                     probe anyway. The measurement wins: either this model does not have one, \
                     or this module is not behind it.",
                    g.name
                ),
            ));
        }

        let verdict = match refusal {
            _ if gateway_boundary.is_some() => gateway_boundary.as_deref().unwrap_or_default(),
            Some(aim_protocols::RefusalKind::NotPresent) => {
                "This module processed the write and refused it because the identifier does not \
                 exist - not because of security. Writes are open here in the session that is \
                 currently available, so a measured mapping could be applied to this module."
            }
            Some(aim_protocols::RefusalKind::SecurityRequired) => {
                "This module checked security before anything else. Writes are locked behind a \
                 seed/key exchange this build does not have, and cannot be reached from here."
            }
            Some(aim_protocols::RefusalKind::WrongSession) => {
                "This module will not take writes in the sessions it grants us. It may accept \
                 them in the programming session, which this build never requests."
            }
            Some(_) => {
                "This module refused for a reason that does not settle the question either way."
            }
            None => {
                "This module did not answer the write request at all, which settles nothing. It \
                 may not implement the service."
            }
        };

        Ok(Payload {
            data: Some(serde_json::json!({
                "module": module_key,
                "address_written_to": match &addr {
                    RequestTarget::Physical(a) => a.clone(),
                    RequestTarget::Functional => String::from("broadcast"),
                },
                "identifier_used": format!("{ABSENT_DID:04X}"),
                "identifier_confirmed_absent": true,
                "extended_session_opened": session_opened,
                "writes_accepted": false,
                "writes_open_without_security": writes_open,
                "refused_because": refusal.map(|r| r.code()),
                "verdict": verdict,
                "security_gateway": gateway,
            })),
            warnings: std::iter::once(Warning::info(
                "nothing_was_written",
                format!(
                    "The identifier {ABSENT_DID:04X} was confirmed absent on this module \
                     immediately before, so the write had nowhere to land. What was measured is \
                     the refusal, not a change."
                ),
            ))
            .chain(gateway_warnings)
            .collect(),
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    /// Community signal definitions that might apply to this vehicle.
    ///
    /// Touches no vehicle: this is a lookup.
    pub fn list_catalog_signals(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("list_catalog_signals", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::LIST_CATALOG_SIGNALS, initiator)
            .and_then(|_| self.list_catalog_inner());
        self.finish("list_catalog_signals", capabilities::LIST_CATALOG_SIGNALS, t0, outcome)
    }

    fn list_catalog_inner(&mut self) -> AimResult<Payload> {
        let vehicle = self.vehicle().cloned();
        let (make, model, year) = match &vehicle {
            Some(v) => (v.make.clone(), v.model.clone(), v.year),
            None => (None, None, None),
        };

        // Asked through the knowledge interface rather than reaching into the
        // catalogue directly. One source today; the ordering and the licence
        // handling are the same the moment there are three.
        let candidates = self.decoders.catalog.signals(&self.knowledge_context());
        let mut warnings = Vec::new();

        if make.is_none() {
            warnings.push(Warning::info(
                "vehicle_not_identified",
                "No manufacturer is known for this vehicle, so no community definitions can be \
                 matched to it. Run identify_vehicle first.",
            ));
        } else if candidates.is_empty() {
            warnings.push(Warning::info(
                "no_community_definitions",
                format!(
                    "This build has no community signal definitions for {}. That is the normal \
                     case: the catalogue covers a few hundred vehicles and many entries are \
                     still empty. Nothing is wrong with your vehicle or your adapter.",
                    make.as_deref().unwrap_or("this make")
                ),
            ));
        }
        if year.is_none() && !candidates.is_empty() {
            warnings.push(Warning::caution(
                "model_year_unknown",
                "The model year is not known, so definitions scoped to particular years are \
                 being withheld. That is usually most of them - of 116 definitions recorded for \
                 one vehicle, only 7 carried no year range.",
            ));
        }

        let related =
            candidates.iter().filter(|c| c.authority == Authority::CommunityRelatedModel).count();
        if related > 0 {
            warnings.push(Warning::caution(
                "definitions_from_another_model",
                format!(
                    "{related} of these come from a DIFFERENT model by the same manufacturer. \
                     {}",
                    Authority::CommunityRelatedModel.explain()
                ),
            ));
        }

        // Credit where the licence requires it, taken from the answers rather
        // than written into this string by hand — the obligation belongs to the
        // content, so it has to follow the content.
        for credit in candidates
            .iter()
            .filter_map(|c| c.provider.licence.attribution())
            .collect::<std::collections::BTreeSet<_>>()
        {
            warnings.push(Warning::info("definition_attribution", credit));
        }

        let signals: Vec<serde_json::Value> = candidates
            .iter()
            .flat_map(|c| {
                let command = c.answer.command;
                command.signals.iter().map(move |s| {
                    serde_json::json!({
                        "signal_id": s.id,
                        "name": s.name,
                        "group": s.path,
                        "unit": s.fmt.unit,
                        "suggested_metric": s.suggested_metric,
                        "module": command.hdr,
                        "asks": command.describe(),
                        "from_catalog": c.source,
                        "authority": c.authority.as_str(),
                        "licence": c.provider.licence.as_str(),
                        // Said on every entry rather than once at the top,
                        // because these get read one at a time.
                        "verification": "unverified",
                    })
                })
            })
            .collect();

        Ok(Payload {
            data: Some(serde_json::json!({
                "make": make,
                "model": model,
                "year": year,
                "count": signals.len(),
                "signals": signals,
                "note":
                    "These are community-recorded claims about what this vehicle answers, not \
                     measurements and not a standard. Reading one is safe - it is a read, and a \
                     module that does not have the identifier says so. What comes back is a \
                     reading to check, never a fact about your vehicle.",
            })),
            warnings,
            ..Default::default()
        })
    }

    /// Ask the vehicle one community-defined signal.
    pub fn read_catalog_signal(&mut self, signal_id: &str, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "read_catalog_signal",
            initiator,
            serde_json::json!({ "signal": signal_id }),
        );
        let outcome = self
            .authorize(capabilities::READ_CATALOG_SIGNAL, initiator)
            .and_then(|_| self.read_catalog_inner(signal_id));
        self.finish("read_catalog_signal", capabilities::READ_CATALOG_SIGNAL, t0, outcome)
    }

    fn read_catalog_inner(&mut self, signal_id: &str) -> AimResult<Payload> {
        self.require_usable()?;
        let context = self.knowledge_context();

        // Resolved and copied out before touching the adapter, so nothing holds
        // a borrow of the decoder set across the request. The first match wins
        // because the answers arrive in authority order — the only place that
        // ordering is allowed to decide anything on a person's behalf, and only
        // between claims of the same kind about the same signal.
        let found = self.decoders.catalog.signals(&context).into_iter().find_map(|c| {
            c.answer
                .command
                .signals
                .iter()
                .find(|s| s.id == signal_id)
                .map(|s| (c.answer.command.clone(), s.clone(), c.authority, c.source.clone()))
        });
        let Some((command, signal, authority, source_key)) = found else {
            return Err(AimError::not_found(format!(
                "no community definition {signal_id:?} applies to this vehicle. \
                 list_catalog_signals shows the ones that do."
            )));
        };

        let Some(request) = command.request_bytes() else {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                format!("the catalogue entry for {signal_id:?} is malformed and cannot be sent"),
            ));
        };
        let Some(address) = command.request_address(self.adapter.protocol().is_29_bit()) else {
            return Err(AimError::new(
                ErrorCode::PreconditionFailed,
                format!(
                    "the catalogue entry for {signal_id:?} is written for a module this vehicle \
                     is not wired to answer from ({}), or needs a way of addressing this app \
                     does not use. Nothing was sent.",
                    command.hdr
                ),
            ));
        };

        // Most community signals live on body modules, and on a 2019 F-250 those
        // are on the second bus. Asked from the primary bus, all 349 definitions
        // read there on 2026-09-28 came back `NO DATA` and were reported as not
        // describing the vehicle, when not one of them had reached its module.
        let target = RequestTarget::Physical(address.clone());
        let budget = self.adapter.capabilities().discovery_budget().read;
        let home = self.reach_module(&address);
        let replies = self.adapter.request_pdu(&request, &target, budget);
        self.restore_bus(home);
        let replies = replies?;

        // A positive response echoes the service with 0x40 added, then the
        // parameter. Anything else is not an answer to this question.
        let expected_service = request[0].wrapping_add(0x40);
        let echo_len = request.len();
        let answer = replies.iter().find(|m| {
            m.payload.first() == Some(&expected_service)
                && m.payload.len() > echo_len
                && m.payload[1..echo_len] == request[1..]
        });

        let Some(answer) = answer else {
            // Say which of the two it was. A module that refused has told us
            // something; a module that said nothing has not.
            let refusal =
                replies.iter().find_map(|m| match aim_protocols::UdsResponse::parse(&m.payload) {
                    Ok(aim_protocols::UdsResponse::Negative { nrc, .. }) => Some(nrc.refusal()),
                    _ => None,
                });
            let detail = match refusal {
                Some(kind) => format!(" The module refused: {}", kind.explain()),
                None => String::new(),
            };
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "signal_id": signal_id,
                    "answered": false,
                    "from_catalog": source_key,
                    "authority": authority.as_str(),
                    "refused_because": refusal.map(|r| r.code()),
                })),
                warnings: vec![Warning::info(
                    "definition_did_not_apply",
                    format!(
                        "The module at {} did not answer service {}.{detail} That is a real \
                         result rather than a failure: it is evidence this definition does not \
                         describe this vehicle.",
                        command.hdr,
                        command
                            .cmd
                            .iter()
                            .next()
                            .map(|(s, p)| format!("{s} parameter {p}"))
                            .unwrap_or_else(|| String::from("?")),
                    ),
                )],
                evidence: self.recorder.last_response_event(),
                ..Default::default()
            });
        };

        let data = &answer.payload[echo_len..];
        let Some(reading) = signal.decode(data, 0) else {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "signal_id": signal_id,
                    "answered": true,
                    "decoded": false,
                    "bytes": aim_types::hex(data),
                })),
                warnings: vec![Warning::caution(
                    "definition_does_not_fit_the_reply",
                    format!(
                        "The module answered with {} bytes, which is too few for this \
                         definition. The definition describes a different vehicle, or a \
                         different model year of this one.",
                        data.len()
                    ),
                )],
                evidence: self.recorder.last_response_event(),
                ..Default::default()
            });
        };

        if reading.no_data {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "signal_id": signal_id,
                    "answered": true,
                    "decoded": false,
                    "no_value": true,
                    "bytes": aim_types::hex(data),
                })),
                warnings: vec![Warning::info(
                    "module_has_no_value",
                    format!(
                        "The module answered, and what it sent means it has no {} to give right \
                         now. A tire sensor does this when the car has been standing.",
                        reading.name
                    ),
                )],
                evidence: self.recorder.last_response_event(),
                ..Default::default()
            });
        }

        let mut warnings = vec![Warning::caution(
            "reading_from_a_community_definition",
            format!(
                "The bytes are measured; what they mean is not. {} This value should be treated \
                 as a reading to check - does it look plausible for this vehicle right now? - \
                 rather than as something the vehicle reported.",
                authority.explain()
            ),
        )];
        if reading.out_of_stated_range {
            warnings.push(Warning::caution(
                "outside_the_definitions_own_range",
                format!(
                    "{} decoded to {:.3}, which is outside the range the definition itself \
                     states. The definition and this vehicle disagree, so this number should \
                     not be used.",
                    signal.name, reading.value
                ),
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "signal_id": reading.id,
                "name": reading.name,
                "answered": true,
                "decoded": true,
                "value": reading.value,
                "unit": reading.unit,
                "label": reading.label,
                "out_of_stated_range": reading.out_of_stated_range,
                "bytes": aim_types::hex(data),
                "module": answer.address,
                "from_catalog": source_key,
                "authority": authority.as_str(),
                "source": "profile_data",
                "verification": "unverified",
            })),
            warnings,
            evidence: self.recorder.last_response_event(),
            ..Default::default()
        })
    }

    /// Try the community readings a person would recognise, and return the ones
    /// this car answered sensibly.
    ///
    /// Only computers already known to be on this car are asked, so an address
    /// from another model costs nothing. `only` limits it to these definitions,
    /// such as the ones that answered last time.
    pub fn read_extras(&mut self, only: Option<BTreeSet<String>>, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("read_extras", initiator, serde_json::json!({ "only": only }));
        let outcome = self.authorize(capabilities::READ_CATALOG_SIGNAL, initiator).and_then(|_| {
            self.require_usable()?;
            let readings = self.read_extras_inner(only.as_ref());
            Ok(Payload::with_data(serde_json::json!({ "readings": readings })))
        });
        self.finish("read_extras", capabilities::READ_CATALOG_SIGNAL, t0, outcome)
    }

    /// Whether this vehicle speaks CAN, which community definitions assume.
    pub(crate) fn capabilities_are_can(&self) -> bool {
        self.adapter.protocol().is_can()
    }

    /// Whether this vehicle addresses its modules with 29-bit identifiers.
    pub(crate) fn is_29_bit(&self) -> bool {
        self.adapter.protocol().is_29_bit()
    }

    /// Every module this car has ever answered from.
    fn modules_on_record(&self) -> Vec<Module> {
        self.vehicle
            .as_ref()
            .and_then(|v| self.store.modules_for_vehicle(&v.id).ok())
            .or_else(|| self.store.modules(&self.session.id).ok())
            .unwrap_or_default()
    }

    /// Where a request to each module this car has is sent.
    pub(crate) fn request_addresses(&self) -> BTreeSet<String> {
        self.modules_on_record()
            .iter()
            .filter_map(|m| match Self::request_target(m) {
                Ok(RequestTarget::Physical(address)) => Some(address),
                _ => None,
            })
            .collect()
    }

    /// Ask one community command and return the data bytes of a positive reply
    /// with the address that sent it. `None` when nothing usable came back.
    pub(crate) fn ask_catalog_command(
        &mut self,
        command: &aim_decoders::signalset::CommandDef,
    ) -> AimResult<Option<(Vec<u8>, String)>> {
        let Some(request) = command.request_bytes() else { return Ok(None) };
        let Some(address) = command.request_address(self.adapter.protocol().is_29_bit()) else {
            return Ok(None);
        };
        let budget = self.adapter.capabilities().discovery_budget().read;
        let home = self.reach_module(&address);
        let replies = self.adapter.request_pdu(&request, &RequestTarget::Physical(address), budget);
        self.restore_bus(home);
        let expected = request[0].wrapping_add(0x40);
        Ok(replies?
            .into_iter()
            .find(|m| {
                m.payload.first() == Some(&expected)
                    && m.payload.len() > request.len()
                    && m.payload[1..request.len()] == request[1..]
            })
            .map(|m| (m.payload[request.len()..].to_vec(), m.address)))
    }

    /// Classify the first usable UDS reply in a batch.
    fn first_uds_outcome(replies: &[aim_adapter::EcuMessage]) -> UdsOutcome {
        use aim_protocols::UdsResponse;
        for m in replies {
            match UdsResponse::parse(&m.payload) {
                Ok(UdsResponse::Positive { .. }) => return UdsOutcome::Positive(m.payload.clone()),
                Ok(UdsResponse::Negative { nrc, .. }) => return UdsOutcome::Refused(nrc),
                Err(_) => continue,
            }
        }
        UdsOutcome::NoAnswer(String::from("no parsable response"))
    }

    /// The printable run of a record, when it plainly is text.
    ///
    /// Returned only when every byte is printable, so a part number is shown as
    /// a part number and a bitfield is not dressed up as mojibake.
    /// Trailing NULs are padding, not content.
    ///
    /// Measured on a 2019 F-250: every identification record is NUL-padded to a
    /// fixed width, so requiring every byte to be printable hid the text in all
    /// of them — including `F190`, which is the VIN sitting in plain ASCII
    /// behind nine zero bytes.
    fn printable_ascii(bytes: &[u8]) -> Option<String> {
        // All NULs, or empty. Either way there is no text here.
        let last = bytes.iter().rposition(|b| *b != 0x00)?;
        let trimmed: &[u8] = &bytes[..=last];
        // A single leading non-printable byte is common in these records: some
        // hold a one-byte format or version marker before the text. It is
        // skipped rather than allowed to hide the rest.
        let body = match trimmed.first() {
            Some(b) if !(0x20..0x7F).contains(b) && trimmed.len() > 1 => &trimmed[1..],
            _ => trimmed,
        };
        if body.is_empty() || !body.iter().all(|b| (0x20..0x7F).contains(b)) {
            return None;
        }
        Some(String::from_utf8_lossy(body).trim().to_string())
    }

    /// Read one module's fault codes over UDS.
    ///
    /// For modules that do not implement the OBD-II emissions services — body,
    /// comfort and instrument modules, which is most of a vehicle. ISO 14229
    /// service 0x19 with a status mask of 0xFF asks for every code whatever its
    /// status bits, and is a public standard that works identically across
    /// manufacturers.
    fn uds_dtcs_for(&mut self, module: &Module) -> AimResult<UdsFaultRead> {
        let addr = Self::request_target(module)?;
        let home = match &addr {
            RequestTarget::Physical(a) => self.reach_module(a),
            RequestTarget::Functional => None,
        };
        let request = aim_protocols::UdsRequest::read_dtc_by_status_mask(0xFF).to_bytes();
        let replies = self.adapter.request_pdu_keeping_partial(&request, &addr, FAULT_MEMORY_READ);
        self.restore_bus(home);

        let messages = replies?;
        let Some(message) = messages.first() else {
            return Err(AimError::no_data("the module did not answer a UDS fault request"));
        };
        // Decoded straight into reports rather than through the JSON shape the
        // full scan uses, so both DTC paths produce the same type and the
        // interface has one thing to render.
        let body = match message.payload.split_first() {
            Some((0x59, rest)) => rest.get(1..).unwrap_or(&[]),
            _ => {
                return Err(AimError::new(
                    ErrorCode::NegativeResponse,
                    format!("{} refused a UDS fault request", module.module_key),
                ))
            }
        };
        let evidence = self.recorder.last_response_event();

        let all = aim_protocols::decode_dtc_by_status_mask(body);
        let not_faults = all.iter().filter(|d| !d.is_fault()).count();
        let reports: Vec<DtcReport> = all
            .iter()
            .filter(|d| d.is_fault())
            .map(|d| self.uds_dtc_report(d, &module.module_key))
            .collect();
        let cut_off = message.cut_off.map(|cut| {
            self.saw_truncated_response = true;
            self.record_cut_off(&module.module_key, cut);
            cut_off_note(&module.module_key, cut, reports.len())
        });

        Ok(UdsFaultRead { reports, not_faults, evidence, cut_off })
    }

    /// Clear one module's fault memory with UDS `14 FF FF FF`, on its own bus.
    ///
    /// Gated exactly as the service 04 clear is, by the caller: a person's
    /// confirmation, the engine off, the vehicle stopped. A refusal says why,
    /// and on a vehicle listed as having a security gateway, that the gateway
    /// is the likely reason; this build does not get around one.
    fn clear_uds_dtcs(&mut self, permit: &Authorization, module: &Module) -> AimResult<Payload> {
        let addr = Self::request_target(module)?;
        let home = match &addr {
            RequestTarget::Physical(a) => self.reach_module(a),
            RequestTarget::Functional => None,
        };
        let request = aim_protocols::UdsRequest::clear_all_dtcs().to_bytes();
        let replies =
            self.adapter.send_changing(permit, &request, &addr, Duration::from_millis(2500));
        self.restore_bus(home);
        let evidence = self.recorder.last_response_event();

        let outcome = Self::first_uds_outcome(&replies?);
        // Accepted, and not finished when the adapter stopped listening. Not
        // a refusal, and not yet a clear either.
        if let UdsOutcome::Refused(nrc) = &outcome {
            if nrc.is_response_pending() {
                return Ok(Payload {
                    data: Some(serde_json::json!({
                        "cleared_by": [],
                        "refused_by": [],
                        "unconfirmed": [module.address.clone()],
                        "service": "uds_0x14",
                    })),
                    warnings: vec![Warning::caution(
                        "clear_not_confirmed",
                        format!(
                            "{} accepted the request and was still working on it when the \
                             adapter stopped listening. Read the codes again to see whether they \
                             are gone.",
                            module.module_key
                        ),
                    )],
                    evidence,
                    module: Some(module.module_key.clone()),
                    ..Default::default()
                });
            }
        }
        if outcome.is_positive() {
            return Ok(Payload {
                data: Some(serde_json::json!({
                    "cleared_by": [module.address.clone()],
                    "refused_by": [],
                    "unconfirmed": [],
                    "service": "uds_0x14",
                })),
                warnings: vec![Warning::info(
                    "cleared_over_uds",
                    format!(
                        "{} does not speak the OBD-II services, so its fault memory was cleared \
                         with UDS 0x14. A fault that is still present will be set again once the \
                         module next sees it.",
                        module.module_key
                    ),
                )],
                evidence,
                module: Some(module.module_key.clone()),
                ..Default::default()
            });
        }

        let refusal = match &outcome {
            UdsOutcome::Refused(nrc) => Some(nrc.refusal()),
            _ => None,
        };
        let gateway = self
            .gateway()
            .filter(|g| g.blocks(aim_decoders::gateways::GatedOperation::ClearFaultCodes))
            .filter(|_| {
                matches!(refusal, Some(aim_protocols::RefusalKind::SecurityRequired) | None)
            });
        let mut message = match &outcome {
            UdsOutcome::Refused(nrc) => {
                format!("{} refused to clear its faults: {}", module.module_key, nrc.description())
            }
            _ => format!("{} did not answer the request to clear its faults", module.module_key),
        };
        if let Some(g) = gateway {
            message.push_str(&format!(". {}", g.boundary()));
        }
        Err(AimError::new(ErrorCode::NegativeResponse, message).with_details(serde_json::json!({
            "module": module.module_key,
            "refused_because": refusal.map(|r| r.code()),
        })))
    }

    /// One UDS fault as the same report type service 03 produces.
    fn uds_dtc_report(&self, d: &aim_protocols::UdsDtc, module_key: &str) -> DtcReport {
        let info = self.decoders.dtcs.describe(&d.base_code).ok();
        let placed = self.place_uds_dtc(d, info.as_ref());
        DtcReport {
            code: d.code.clone(),
            // UDS reports status as bits rather than as a service, so the
            // distinction comes from the bits themselves.
            status: match d.confirmed() {
                true => DtcStatus::Confirmed,
                false => DtcStatus::Pending,
            },
            module: module_key.to_string(),
            description: info.as_ref().and_then(|i| i.description.clone()),
            structural_summary: info
                .as_ref()
                .map(|i| i.structural_summary.clone())
                .unwrap_or_default(),
            failure_type: self.failure_type_of(d),
            failing_now: Some(d.test_failed()),
            warning_lamp: Some(d.warning_indicator_requested()),
            verification: info
                .as_ref()
                .map(|i| i.verification)
                .unwrap_or(aim_types::VerificationStatus::Unverified),
            is_generic: info.as_ref().map(|i| i.is_generic).unwrap_or(false),
            region: placed.region,
            part: placed.part,
        }
    }

    /// How a UDS fault failed, when its failure type is a standard one.
    fn failure_type_of(&self, d: &aim_protocols::UdsDtc) -> Option<String> {
        self.decoders.failure_types.meaning(d.failure_type).map(str::to_string)
    }

    /// Roughly where a UDS fault's subject is, and what kind of part.
    ///
    /// From the two-byte base code, which is the J2012 code. The three-byte
    /// form was passed here once, did not parse as a code, and no UDS fault
    /// was ever placed.
    fn place_uds_dtc(
        &self,
        d: &aim_protocols::UdsDtc,
        info: Option<&aim_decoders::DtcInfo>,
    ) -> aim_decoders::Placement {
        match info {
            Some(i) => self.decoders.parts.place_dtc(&d.base_code, i.system, i.is_generic),
            None => aim_decoders::Placement::unknown(),
        }
    }

    /// Say how many records were left out because their bits describe no fault.
    ///
    /// Said rather than silently dropped: the raw reply is in the flight
    /// recorder, and a count that does not match it should be explained.
    fn not_faults_warning(from: &str, count: usize) -> Option<Warning> {
        (count > 0).then(|| {
            Warning::info(
                "uds_codes_not_faults",
                format!(
                    "{count} code(s) from {from} reported no fault status - their self-tests \
                     have not completed - so they are not listed or recorded as faults."
                ),
            )
        })
    }

    /// Put one fault that was read into the session's record.
    ///
    /// Every path that reads fault codes comes through here, whatever it asked.
    /// The UDS paths used to show their codes and store nothing, so the session
    /// history, its export and the comparison between two visits were built
    /// from the emissions modules alone — and a brake fault that appeared since
    /// last time was reported as "no faults changed".
    ///
    /// The code is stored as it was read. A UDS code keeps its failure type
    /// (`C0035-00`); the comparison knows that is the same fault as a service
    /// 03 `C0035`.
    /// Note in the session that a module's fault list was not whole, so a later
    /// comparison does not read the codes that never arrived as gone.
    fn record_cut_off(&self, module_key: &str, cut: aim_adapter::CutOff) {
        let _ = self.store.append_event(
            &self.session.id,
            EventKind::FaultListCutOff {
                module_key: module_key.to_string(),
                announced: cut.announced,
                received: cut.received,
            },
        );
    }

    fn record_dtc_read(&self, module: &Module, report: &DtcReport) -> AimResult<()> {
        self.store.record_dtc(&DtcRecord {
            session_id: self.session.id.clone(),
            module_id: module.id.clone(),
            code: report.code.clone(),
            status: report.status,
            description: report.description.clone(),
            occurrence: 1,
            freeze_frame_ref: None,
            read_at: now(),
        })?;
        let _ = self.store.append_event(
            &self.session.id,
            EventKind::DtcRead {
                module_key: module.module_key.clone(),
                code: report.code.clone(),
                status: report.status,
            },
        );
        Ok(())
    }

    fn decode_uds_dtcs(&self, payload: &[u8], module_key: &str) -> DtcReadOutcome {
        use aim_protocols::UdsResponse;
        let parsed = match UdsResponse::parse(payload) {
            Ok(p) => p,
            Err(e) => return DtcReadOutcome::refused(e.message, None),
        };
        let data = match &parsed {
            UdsResponse::Positive { data, .. } => data.clone(),
            // The refusal reason is kept, not flattened to "declined". A module
            // that says securityAccessDenied has told us it *has* fault memory
            // and will not show it, which is a different fact from one that says
            // the service does not exist.
            UdsResponse::Negative { nrc, .. } => {
                return DtcReadOutcome::refused(
                    format!("declined: {}", nrc.description()),
                    Some(nrc.refusal()),
                )
            }
        };
        // Skip the echoed sub-function byte before the availability mask.
        let body = data.split_first().map(|(_, rest)| rest).unwrap_or(&[]);
        let (dtcs, not_faults): (Vec<_>, Vec<_>) =
            aim_protocols::decode_dtc_by_status_mask(body).into_iter().partition(|d| d.is_fault());
        DtcReadOutcome {
            not_faults: not_faults.len(),
            dtcs: dtcs
                .iter()
                .map(|d| {
                    // Looked up on the two-byte base code, because that is what
                    // the catalogue is keyed on. A code with no entry keeps its
                    // structural decoding and gets no description rather than
                    // an invented one — the same rule service 03 follows, and
                    // it matters more here: a body or chassis code from a
                    // module nobody legislated is exactly the case where this
                    // build is most likely to have nothing to say.
                    let info = self.decoders.dtcs.describe(&d.base_code).ok();
                    let placed = self.place_uds_dtc(d, info.as_ref());
                    serde_json::json!({
                        "code": d.code,
                        "base_code": d.base_code,
                        "description": info.as_ref().and_then(|i| i.description.clone()),
                        "structural_summary": info.as_ref().map(|i| i.structural_summary.clone()),
                        // The last two digits, which mostly mean the same on
                        // every make and may be all there is to go on.
                        "failure_type": self.failure_type_of(d),
                        // An uncatalogued code carries what can be done about
                        // it rather than ending the trail. This is the case
                        // that matters most here: a body or chassis code from
                        // a module nobody legislated is exactly where this
                        // build is most likely to have nothing to say.
                        "next_steps": info
                            .as_ref()
                            .filter(|i| i.description.is_none())
                            .map(|i| Self::unknown_dtc_next_steps(&d.code, module_key, i)),
                        "is_generic": info.as_ref().map(|i| i.is_generic),
                        // Roughly where, and what kind of part. Read from the
                        // code's first two bytes, which are the J2012 code.
                        "region": placed.region,
                        "part": placed.part,
                        "status": d.status,
                        "status_summary": d.status_summary(),
                        "failing_now": d.test_failed(),
                        "confirmed": d.confirmed(),
                        "warning_lamp": d.warning_indicator_requested(),
                    })
                })
                .collect(),
            reports: dtcs.iter().map(|d| self.uds_dtc_report(d, module_key)).collect(),
            note: None,
            refusal: None,
            cut_off: None,
        }
    }

    /// Emissions readiness from every module that keeps it.
    ///
    /// Reading this from one module is what the app used to do, and it was
    /// quietly wrong. Measured on a real 2019 truck: the engine controller and
    /// the transmission controller both answer PID 01, and they disagree —
    /// 195 warm-ups against 218, 11601 km since the codes were cleared against
    /// 11605. Neither is faulty. Each module keeps its own counters and clears
    /// them on its own schedule, so a card that reads "the" readiness state and
    /// shows one number is picking a winner without saying so.
    ///
    /// This reads all of them and reports the disagreement as a fact, because
    /// that is what it is.
    pub fn read_readiness(&mut self, initiator: &str) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation("read_readiness", initiator, serde_json::json!({}));
        let outcome = self
            .authorize(capabilities::READ_LIVE_DATA, initiator)
            .and_then(|_| self.readiness_inner());
        self.finish("read_readiness", capabilities::READ_LIVE_DATA, t0, outcome)
    }

    fn readiness_inner(&mut self) -> AimResult<Payload> {
        self.require_usable()?;
        const SIGNALS: [&str; 4] = [
            "monitor_status",
            "distance_since_cleared",
            "warmups_since_cleared",
            "distance_with_mil_on",
        ];

        let modules = self.store.modules(&self.session.id)?;
        if modules.is_empty() {
            return Err(AimError::not_found(
                "no modules have been discovered yet; run a scan first",
            ));
        }

        let mut per_module = Vec::new();
        let mut warnings = Vec::new();
        let mut values = Vec::new();
        let mut evidence = None;

        for module in &modules {
            // Readiness is emissions data, and only an emissions module has
            // any. Asking the rest cost a 2019 F-250 (2026-12-23) 116 requests
            // after a full scan: four each to the 25 modules on its second
            // bus, sent on the wrong wires because nothing here changes bus,
            // and to four body modules that refused every one.
            let elsewhere = !VehicleBus::of_module_key(&module.module_key).answers_obd2();
            let ruled_out = match Self::request_target(module) {
                Ok(RequestTarget::Physical(address)) => {
                    in_legislated_range(&address) == serde_json::json!(false)
                }
                _ => false,
            };
            if elsewhere || ruled_out {
                continue;
            }
            let mut read = Vec::new();
            for signal in SIGNALS {
                let Ok(pid) = self.resolve_signal(signal) else { continue };
                match self.sample(module, pid) {
                    Ok((decoded, ev)) => {
                        evidence = ev.or(evidence);
                        read.extend(decoded);
                    }
                    // The first is the one every module that keeps readiness
                    // has to answer. No answer to it is the answer to the rest.
                    Err(_) if read.is_empty() => break,
                    Err(_) => {}
                }
            }
            // A module that answers none of them simply does not keep readiness
            // state. That is normal for a body or transmission controller and
            // is not worth a warning.
            if read.is_empty() {
                continue;
            }
            per_module.push(serde_json::json!({
                "module": module.module_key,
                "address": module.address,
                "name": module.name,
                "values": read,
            }));
            values.extend(read);
        }

        if per_module.is_empty() {
            return Err(AimError::no_data("no module reported emissions readiness"));
        }

        // Do any two modules disagree about how far the vehicle has gone since
        // its codes were cleared? That is the number a buyer leans on, so a
        // split in it has to be visible rather than averaged away.
        let distances: Vec<(String, f64)> = per_module
            .iter()
            .filter_map(|m| {
                let key = m["module"].as_str()?.to_string();
                let v = m["values"]
                    .as_array()?
                    .iter()
                    .find(|v| v["signal_id"] == "distance_since_cleared")?
                    .get("value")?
                    .get("value")?
                    .as_f64()?;
                Some((key, v))
            })
            .collect();
        let disagreement = match (
            distances.iter().map(|(_, v)| *v).fold(f64::MAX, f64::min),
            distances.iter().map(|(_, v)| *v).fold(f64::MIN, f64::max),
        ) {
            (lo, hi) if distances.len() > 1 && (hi - lo) > 1.0 => Some(hi - lo),
            _ => None,
        };
        if let Some(spread) = disagreement {
            warnings.push(Warning::info(
                "modules_disagree_on_readiness",
                format!(
                    "the modules differ by {spread:.0} km on distance since the codes were \
                     cleared. This is normal — each module keeps its own counters — but it \
                     means there is no single answer, so both are shown."
                ),
            ));
        }

        Ok(Payload {
            data: Some(serde_json::json!({
                "modules": per_module,
                "module_count": per_module.len(),
                "disagreement_km": disagreement,
            })),
            values,
            warnings,
            evidence,
            module: None,
        })
    }

    /// Request one service 01 PID, decode it, and record every value.
    fn sample(&mut self, module: &Module, pid: u8) -> AimResult<(Vec<DecodedValue>, Option<i64>)> {
        let request = ObdRequest::current_data(pid);
        let (message, evidence) = self.request_module(module, &request)?;
        let payload = Self::payload_of(&message, &request)?;
        let observed_at = now();
        let mut values = self.decoders.pids.decode(0x01, pid, &payload, observed_at)?;

        for value in &mut values {
            if let Some(e) = evidence {
                value.provenance = value.provenance.clone().with_evidence_ref(e);
            }
            self.store.record_measurement(&measurement_from(
                &self.session.id,
                &module.id,
                value,
            ))?;
            let _ = self.store.append_event(
                &self.session.id,
                EventKind::MeasurementRecorded {
                    module_key: module.module_key.clone(),
                    signal_id: value.signal_id.clone(),
                    value: value.value.as_f64(),
                    unit: value.unit.clone(),
                    raw_hex: value.provenance.raw_hex.clone(),
                },
            );
        }

        // Readings that tell us about vehicle state feed the precondition
        // checks, so an L1 test's "engine off" requirement is evaluated
        // against observation rather than an assumption.
        self.observe_conditions(&values);
        Ok((values, evidence))
    }

    fn observe_conditions(&mut self, values: &[DecodedValue]) {
        for v in values {
            match v.signal_id.as_str() {
                "engine_rpm" => {
                    if let Some(rpm) = v.value.as_f64() {
                        self.conditions.engine_running = rpm > 250.0;
                        self.conditions.ignition_on = true;
                    }
                }
                "vehicle_speed" => self.conditions.vehicle_speed_kph = v.value.as_f64(),
                "control_module_voltage" => self.conditions.battery_voltage = v.value.as_f64(),
                _ => {}
            }
        }
    }

    /// Resolve a signal id or PID spelling to a service 01 PID number.
    ///
    /// A signal id (`engine_rpm`) is always preferred and is what the UI and
    /// the agent should send. A bare number is a convenience for exploration,
    /// and its spelling decides the base in one fixed order, so the same string
    /// always means the same PID:
    ///
    /// | Spelling | Base | Example |
    /// |----------|------|---------|
    /// | `0x`-prefixed | hex | `0x0C` → PID 0x0C |
    /// | all decimal digits | decimal | `12` → PID 0x0C |
    /// | contains a hex letter | hex | `0C`, `1F` → PID 0x0C, 0x1F |
    ///
    /// Decimal is tried before bare hex deliberately. Reading the wrong sensor
    /// and reporting it confidently is the worst failure this layer can have,
    /// so the rule is fixed and documented rather than inferred per call.
    fn resolve_signal(&self, signal: &str) -> AimResult<u8> {
        if let Some((service, pid)) = self.decoders.pids.address_of(signal) {
            if service != 0x01 {
                return Err(AimError::bad_request(format!(
                    "{signal:?} is a service {service:02X} signal, not live data"
                )));
            }
            return Ok(pid);
        }
        let t = signal.trim();
        let parsed = match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            Some(hex) => u8::from_str_radix(hex, 16).ok(),
            None => t.parse::<u8>().ok().or_else(|| u8::from_str_radix(t, 16).ok()),
        };
        parsed.ok_or_else(|| {
            AimError::new(
                ErrorCode::DecoderNotFound,
                format!("{signal:?} is neither a known signal id nor a PID number"),
            )
        })
    }

    /// Clear diagnostic trouble codes.
    ///
    /// L1: a person can, with an approval for exactly this module or for every
    /// module, the engine off and the vehicle stopped. A model cannot, by any
    /// route. A refusal happens before any byte reaches the vehicle.
    pub fn clear_dtcs(
        &mut self,
        module_key: Option<&str>,
        initiator: &str,
        approval: Option<HumanApproval>,
    ) -> ToolResult {
        let t0 = Instant::now();
        self.record_invocation(
            "clear_dtcs",
            initiator,
            serde_json::json!({
                "module": module_key,
                "approval_presented": approval.is_some(),
            }),
        );
        let subject = crate::approvals::clear(module_key);
        let outcome = self
            .authorize_change(capabilities::CLEAR_DTCS, initiator, &subject, approval)
            .and_then(|permit| self.clear_dtcs_inner(&permit, module_key));
        // Whatever it did, a scan from before an attempt to clear is not a
        // description of the vehicle any more.
        self.last_full_scan = None;
        self.finish("clear_dtcs", capabilities::CLEAR_DTCS, t0, outcome)
    }

    fn clear_dtcs_inner(
        &mut self,
        permit: &Authorization,
        module_key: Option<&str>,
    ) -> AimResult<Payload> {
        self.require_usable()?;
        let request = ObdRequest::bare(Service::ClearDtcs);
        let target = match module_key {
            Some(k) => {
                let module = self.module_by_key(k)?;
                // A module that does not speak OBD-II is cleared in the
                // language its codes were read in. Asked with service 04, a
                // body module says nothing and its codes stay, which is how a
                // clear after a repair used to fail with "no data".
                if !VehicleBus::of_module_key(&module.module_key).answers_obd2() {
                    return self.clear_uds_dtcs(permit, &module);
                }
                // One module was confirmed, so one module is asked. Where it
                // cannot be addressed on its own (the K-line, or an address
                // whose request counterpart is unknown) the only way to send
                // the clear is to every module, and that is not what anyone
                // confirmed. This used to fall back to the broadcast silently.
                match Self::request_target(&module) {
                    Ok(target @ RequestTarget::Physical(_)) => target,
                    _ => {
                        return Err(AimError::new(
                            ErrorCode::PreconditionFailed,
                            format!(
                                "{k} cannot be asked to clear on its own: on this vehicle a clear \
                                 sent to it would reach every module. Nothing was cleared. \
                                 Clearing every module is a separate choice."
                            ),
                        )
                        .with_details(serde_json::json!({
                            "module": k,
                            "would_reach_every_module": true,
                        })));
                    }
                }
            }
            None => RequestTarget::Functional,
        };
        let messages = match self.adapter.request_changing(permit, &request, &target) {
            Ok(messages) => messages,
            // A module on the primary bus that answers none of the OBD-II
            // services is a body module reached through a gateway, and is
            // cleared the way it was read.
            Err(e) if e.code == ErrorCode::NoData && module_key.is_some() => {
                let module = self.module_by_key(module_key.unwrap_or_default())?;
                return self.clear_uds_dtcs(permit, &module);
            }
            Err(e) => return Err(e),
        };
        let evidence = self.recorder.last_response_event();
        let answers = ClearAnswers::of(&messages);

        // One module asked, and it says it has no such service: it is cleared
        // the way its codes were read, as one that answers nothing would be.
        if let (Some(k), [(_, nrc)], true, true) = (
            module_key,
            answers.refused.as_slice(),
            answers.cleared.is_empty(),
            answers.pending.is_empty(),
        ) {
            if nrc.refusal() == aim_protocols::RefusalKind::NotPresent {
                let module = self.module_by_key(k)?;
                return self.clear_uds_dtcs(permit, &module);
            }
        }

        // Every module that answered said no. Nothing was erased, and saying
        // "cleared" here is how a refusal reads as a repair.
        if answers.cleared.is_empty() && answers.pending.is_empty() {
            let message = if answers.refused.is_empty() {
                String::from(
                    "no module answered the request to clear codes in a way that could be read",
                )
            } else {
                format!("nothing was cleared: {}", answers.refusals())
            };
            return Err(AimError::new(ErrorCode::NegativeResponse, message).with_details(
                serde_json::json!({
                    "refused_by": answers.refused_json(),
                }),
            ));
        }

        let mut warnings = Vec::new();
        if !answers.refused.is_empty() {
            warnings.push(Warning::caution(
                "clear_partly_refused",
                format!(
                    "Not every module cleared its codes: {}. Those codes are still stored.",
                    answers.refusals()
                ),
            ));
        }
        if !answers.pending.is_empty() {
            warnings.push(Warning::caution(
                "clear_not_confirmed",
                format!(
                    "{} accepted the request and was still working on it when the adapter \
                     stopped listening. Read the codes again to see whether they are gone.",
                    answers.pending.join(", ")
                ),
            ));
        }
        Ok(Payload {
            data: Some(serde_json::json!({
                "cleared_by": answers.cleared,
                "refused_by": answers.refused_json(),
                "unconfirmed": answers.pending,
            })),
            warnings,
            evidence,
            module: module_key.map(|k| k.to_string()),
            ..Default::default()
        })
    }
}

/// What each module said to a service 04 clear.
///
/// The answers have to be read: a module that refuses answers too, with
/// `7F 04 <reason>`, and listing every answer as a clear reports a refusal as
/// a repair. `7F 04 78` is neither: the module accepted the request and had
/// not finished when the adapter stopped listening.
#[derive(Debug, Default)]
struct ClearAnswers {
    cleared: Vec<String>,
    refused: Vec<(String, aim_protocols::NegativeResponseCode)>,
    pending: Vec<String>,
}

impl ClearAnswers {
    fn of(messages: &[EcuMessage]) -> ClearAnswers {
        let mut answers = ClearAnswers::default();
        for m in messages {
            match ObdResponse::parse(&m.payload, false) {
                Ok(ObdResponse::Positive { service: 0x04, .. }) => {
                    answers.cleared.push(m.address.clone())
                }
                Ok(ObdResponse::Negative { service: 0x04, nrc }) if nrc.is_response_pending() => {
                    answers.pending.push(m.address.clone())
                }
                Ok(ObdResponse::Negative { service: 0x04, nrc }) => {
                    answers.refused.push((m.address.clone(), nrc))
                }
                // A stray reply to something else is not an answer to this.
                _ => {}
            }
        }
        answers
    }

    fn refusals(&self) -> String {
        self.refused
            .iter()
            .map(|(address, nrc)| format!("{address} refused ({})", nrc.description()))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn refused_json(&self) -> serde_json::Value {
        self.refused
            .iter()
            .map(|(address, nrc)| {
                serde_json::json!({
                    "address": address,
                    "reason": nrc.description(),
                    "refused_because": nrc.refusal().code(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_safety::CapabilityRegistry;

    fn answer(address: &str, payload: &[u8]) -> EcuMessage {
        EcuMessage {
            address: address.into(),
            payload: payload.to_vec(),
            raw_lines: Vec::new(),
            cut_off: None,
        }
    }

    /// "I have none" and "I will not say" are different answers, whichever
    /// service was asked, and neither is a reply that could not be read.
    #[test]
    fn a_refusal_says_whether_the_thing_is_absent_or_withheld() {
        use aim_calibration::NotGiven;
        // Request out of range, service not supported, sub-function not
        // supported: to UDS 22, and to OBD-II service 09.
        for reply in [[0x7F, 0x22, 0x31], [0x7F, 0x22, 0x11], [0x7F, 0x09, 0x12]] {
            let (state, reason) = refusal_of(&reply).expect("a refusal");
            assert_eq!(state, NotGiven::NotSupported, "{reply:02X?}");
            assert!(reason.starts_with("the module refused"), "{reason}");
        }
        // Security access denied, conditions not correct: it may well be there.
        for reply in [[0x7F, 0x22, 0x33], [0x7F, 0x09, 0x22]] {
            assert_eq!(refusal_of(&reply).unwrap().0, NotGiven::Refused, "{reply:02X?}");
        }
        // Not refusals at all.
        assert!(refusal_of(&[0x62, 0xF1, 0x91, 0x41]).is_none());
        assert!(refusal_of(&[0x7F, 0x22]).is_none());
        assert!(refusal_of(&[]).is_none());
    }

    /// A refusal is an answer too. Listed as a clear, it reads as a repair.
    #[test]
    fn a_module_that_refuses_a_clear_is_not_listed_as_cleared() {
        let answers = ClearAnswers::of(&[
            answer("7E8", &[0x44]),
            answer("7E9", &[0x7F, 0x04, 0x22]),
            answer("7EA", &[0x7F, 0x04, 0x78]),
            // A stray reply to something else.
            answer("7EB", &[0x41, 0x0C, 0x1A, 0xF8]),
        ]);
        assert_eq!(answers.cleared, ["7E8"]);
        assert_eq!(answers.refused.len(), 1);
        assert_eq!(answers.refused[0].0, "7E9");
        assert_eq!(answers.pending, ["7EA"]);
        let said = answers.refusals();
        assert!(said.starts_with("7E9 refused ("), "{said}");
        assert_eq!(answers.refused_json()[0]["address"], "7E9");
    }

    /// A full scan must ask in the addressing the vehicle answers in.
    ///
    /// Measured on a 2023 Odyssey: its modules sit at `18DAF110` and
    /// `18DAF11E`, and the 11-bit sweep spent sixty seconds finding nothing
    /// before reporting the vehicle had no modules at all.
    #[test]
    fn a_full_scan_addresses_a_29_bit_vehicle_in_29_bit() {
        let addrs = scan_addresses(aim_types::ObdProtocol::Iso15765Can29_500);
        // The engine and transmission controllers on the vehicle this was
        // measured against, addressed for a request rather than a response.
        assert!(addrs.contains(&String::from("18DA10F1")), "the engine controller is unreachable");
        assert!(addrs.contains(&String::from("18DA1EF1")));
        // The functional target is a broadcast, not a module.
        assert!(!addrs.contains(&String::from("18DA33F1")));
        assert_eq!(addrs.len(), 255);

        // An 11-bit vehicle keeps the range it had.
        let eleven = scan_addresses(aim_types::ObdProtocol::Iso15765Can11_500);
        assert!(eleven.contains(&String::from("7E0")));
        assert!(!eleven.contains(&String::from("7DF")), "the broadcast id is not a module");
        assert_eq!(eleven.len(), UDS_SCAN_RANGE.count() - 1);

        // Nothing 11-bit leaks into the 29-bit sweep or the reverse.
        assert!(addrs.iter().all(|a| a.len() == 8));
        assert!(eleven.iter().all(|a| a.len() == 3));
    }

    /// The sweep reaches the addresses vehicles actually use, not the ones the
    /// convention says they should.
    ///
    /// Measured on a 2019 F-250's secondary bus on 2026-09-11: a module
    /// answered TesterPresent at `7F1`. The range stopped at `7EF` — the tidy
    /// end of the conventional OBD-II block — so that module, and any other
    /// past it, could never have been found.
    #[test]
    fn the_sweep_reaches_past_the_conventional_block() {
        let addrs = scan_addresses(aim_types::ObdProtocol::Iso15765Can11_500);
        assert!(
            addrs.contains(&String::from("7F1")),
            "a module measured at 7F1 on a real vehicle must be inside the sweep"
        );
        assert!(addrs.contains(&String::from("7FF")), "the range runs to the end of the block");
        // Still not the broadcast: probing it makes every emissions ECU answer
        // at once, which is a different question from "who is at this address".
        assert!(!addrs.contains(&String::from("7DF")));
    }

    /// A record is shown as text only when it plainly is text, so a part number
    /// reads as one and a bitfield is not dressed up as mojibake.
    #[test]
    fn only_printable_records_are_offered_as_text() {
        assert_eq!(
            DiagnosticService::printable_ascii(b"37805-5MR-C120"),
            Some(String::from("37805-5MR-C120"))
        );
        assert_eq!(DiagnosticService::printable_ascii(&[0x01, 0xFF, 0x00]), None);
        // One unprintable byte is enough: a record is text or it is not.
        assert_eq!(DiagnosticService::printable_ascii(b"AB\x00CD"), None);
        assert_eq!(DiagnosticService::printable_ascii(&[]), None);
    }

    /// A refusal and a silence are different facts and must not merge.
    #[test]
    fn a_refusal_carries_its_reason_and_a_silence_does_not_pretend_to() {
        use aim_protocols::NegativeResponseCode;

        let locked = UdsOutcome::Refused(NegativeResponseCode::SecurityAccessDenied);
        assert!(!locked.is_positive());
        assert_eq!(locked.refusal_code(), Some("module_refused_security_required"));
        assert!(locked.detail().is_some_and(|d| d.contains("seed/key")));

        let absent = UdsOutcome::Refused(NegativeResponseCode::RequestOutOfRange);
        assert_eq!(absent.refusal_code(), Some("module_refused_not_present"));

        // Silence gives no reason, and none is invented for it.
        let quiet = UdsOutcome::NoAnswer(String::from("timed out"));
        assert_eq!(quiet.refusal_code(), None);

        assert!(UdsOutcome::Positive(vec![0x62]).is_positive());
        assert_eq!(UdsOutcome::Positive(vec![0x62]).detail(), None);
    }

    /// The legislated block is an 11-bit concept; 29-bit gets no invented one.
    #[test]
    fn the_legislated_range_is_left_unstated_where_it_is_undefined() {
        assert_eq!(in_legislated_range("7E0"), serde_json::json!(true));
        assert_eq!(in_legislated_range("7E7"), serde_json::json!(true));
        assert_eq!(in_legislated_range("760"), serde_json::json!(false));
        assert_eq!(in_legislated_range("18DA10F1"), serde_json::Value::Null);
    }

    /// Every capability id this service uses must exist in the registry.
    /// A typo here would mean an operation is refused as "unknown" at runtime
    /// rather than at compile time, so it is checked once, here.
    #[test]
    fn every_capability_the_service_uses_is_registered() {
        let registry = CapabilityRegistry::phase1();
        for id in [
            capabilities::CONNECT,
            capabilities::DISCONNECT,
            capabilities::HEALTH,
            capabilities::IDENTIFY_VEHICLE,
            capabilities::SCAN_MODULES,
            capabilities::MODULE_IDENTITY,
            capabilities::READ_DTCS,
            capabilities::READ_FREEZE_FRAME,
            capabilities::READ_PID,
            capabilities::READ_LIVE_DATA,
            capabilities::READ_SUPPORTED_PIDS,
            capabilities::CLEAR_DTCS,
        ] {
            assert!(
                registry.get(id).is_some(),
                "capability {id} is used by the service but not registered"
            );
        }
    }

    #[test]
    fn clearing_codes_is_enabled_for_a_person_but_never_for_the_agent() {
        // The asymmetry is the design. A person can clear codes; the model
        // cannot, because the readiness monitors it destroys are the evidence a
        // used-car buyer most needs and rebuilding them costs 50 to 100 miles.
        let registry = CapabilityRegistry::phase1();
        let cap = registry.get(capabilities::CLEAR_DTCS).unwrap();
        assert!(cap.level <= aim_safety::MAX_ENABLED_LEVEL, "a person must be able to clear codes");
        assert!(cap.level.requires_confirmation(), "and never without saying so explicitly");
        assert!(cap.mutating, "it changes the vehicle and must be audited as such");
    }

    #[test]
    fn as_built_supports_ford_family_marques_case_insensitively() {
        for make in ["Ford", "Lincoln", "Mercury"] {
            assert!(make_has_as_built(make), "{make} must support as-built files");
            assert_eq!(as_built_unsupported_reason(Some(make)), None);
        }
        for make in [" ford ", "FORD", " lincoln ", "MERCURY"] {
            assert!(make_has_as_built(make), "{make:?} must be recognized after normalization");
        }
        // How a VIN decode actually names a Ford. An equality test refused
        // these, which refused the F-250 its own as-built file.
        for make in ["Ford Motor Company (US, truck)", "Ford Motor Company", "Ford (US)"] {
            assert!(make_has_as_built(make), "{make:?} is a Ford");
        }
    }

    /// A 2016 Mazda3's file is Ford's format, and its VIN decodes as
    /// "Mazda (Japan)". Accepted, but its block numbering is not treated as
    /// measured, and the Motorcraft page is not offered for it.
    #[test]
    fn as_built_accepts_mazda_without_claiming_its_layout_is_measured() {
        for make in ["Mazda", "MAZDA", "Mazda (Japan)"] {
            assert!(make_has_as_built(make), "{make:?} issues Ford-format as-built files");
            assert_eq!(as_built_unsupported_reason(Some(make)), None);
            assert!(!as_built_layout_measured(make), "{make:?}: numbering not measured yet");
            assert_eq!(as_built_download_page(Some(make)), None, "no Motorcraft page for {make:?}");
        }
        for make in ["Ford", "Ford Motor Company (US, truck)", "Lincoln", "Mercury"] {
            assert!(as_built_layout_measured(make), "{make:?}");
            assert!(as_built_download_page(Some(make)).is_some());
        }
        // An unidentified make keeps the behaviour from before makes were
        // told apart.
        assert!(as_built_download_page(None).is_some());
        assert!(AS_BUILT_LAYOUT_UNMEASURED.contains("0xDE00"));
    }

    #[test]
    fn as_built_rejects_other_marques() {
        for make in ["Honda", "Toyota"] {
            assert!(!make_has_as_built(make), "{make} must not support Ford as-built files");
            assert!(as_built_unsupported_reason(Some(make)).is_some());
        }
        assert!(!make_has_as_built(""));
        assert!(!make_has_as_built("Bedford"), "a whole word, not a substring");
    }

    #[test]
    fn as_built_unknown_make_is_not_refused_and_message_names_ford_layout() {
        assert_eq!(as_built_unsupported_reason(None), None);
        let reason = as_built_unsupported_reason(Some("Honda"))
            .expect("a known make without these files must be refused");
        assert!(reason.contains("Honda"));
        assert!(reason.contains("0xDE00"));
    }

    /// Counted over the whole vehicle: one bus reading nothing does not make
    /// the vehicle unread, and every bus reading nothing does.
    #[test]
    fn a_fault_list_warning_is_about_the_whole_count() {
        assert!(fault_list_warning(0, 35).is_none());
        let some = fault_list_warning(6, 35).unwrap();
        assert_eq!(some.code, FAULT_LISTS_PARTLY_READ);
        assert!(some.message.starts_with("6 of 35"), "{}", some.message);
        let all = fault_list_warning(35, 35).unwrap();
        assert_eq!(all.code, FAULT_LISTS_UNREAD);
        assert!(all.message.starts_with("35 modules"), "{}", all.message);
    }

    #[test]
    fn a_silent_second_bus_on_a_gm_says_where_its_network_actually_is() {
        let note = second_bus_note_for_make("General Motors (US)").expect("a GM is recognised");
        assert!(note.contains("pin 1"), "{note}");
        assert!(second_bus_note_for_make("CHEVROLET").is_some());
        assert_eq!(second_bus_note_for_make("Ford Motor Company (US, truck)"), None);
        assert_eq!(second_bus_note_for_make("Honda (Japan)"), None);
    }
}
