//! Shared server state.
//!
//! # Why the service sits behind a blocking mutex
//!
//! There is exactly one adapter and one vehicle. Vehicle I/O is blocking by
//! nature — an ELM327 exchange is a write followed by a wait for a `>` prompt —
//! and two overlapping requests on one serial port would interleave into
//! garbage. So the [`DiagnosticService`] lives behind a `std::sync::Mutex` and
//! every handler that touches it goes through [`AppState::with_service`], which
//! hops onto a blocking thread first. The async runtime is never blocked, and
//! the vehicle only ever sees one conversation at a time.

use crate::error::{ApiError, ApiResult};
#[cfg(feature = "serial")]
use aim_adapter::identify_transport;
use aim_adapter::{DiagnosticAdapter, Elm327Adapter, Elm327Config};
use aim_decoders::DecoderSet;
use aim_diagnostics::DiagnosticService;
use aim_safety::{ApprovalDesk, SafetyGate};
use aim_session::SessionStore;
use aim_simulator::{AdapterPersonality, ScenarioId, SimulatedTransport};
use aim_tools::ToolRegistry;
use aim_types::{AimError, ErrorCode};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Which transport a connection should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportChoice {
    /// A real serial port. On Windows a paired Bluetooth ELM327 is an outgoing
    /// COM port, so this is also the Bluetooth path.
    Serial,
    /// The in-process virtual vehicle.
    Simulator,
}

/// Which emulated adapter the simulator should pretend to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonalityChoice {
    /// A genuine ELM327 v1.5.
    Genuine,
    /// The cheap Bluetooth clone. The default, because it is the harsher test
    /// and it is what is actually plugged into the development truck.
    Clone,
}

impl PersonalityChoice {
    fn build(self) -> AdapterPersonality {
        match self {
            PersonalityChoice::Genuine => AdapterPersonality::genuine_v1_5(),
            PersonalityChoice::Clone => AdapterPersonality::cheap_clone_v2_1(),
        }
    }
}

impl ServerConfig {
    /// The calibration files on this computer, when this build has a place
    /// for them. The one way anything here reaches them.
    pub fn calibration_library(&self) -> Option<aim_calibration::Library> {
        self.calibrations_dir.clone().map(aim_calibration::Library::at)
    }
}

/// How the server was launched. Supplies the defaults a connect request omits.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Default transport for a connect request that does not name one.
    pub default_transport: TransportChoice,
    /// Default serial port.
    pub default_port: Option<String>,
    /// Default simulator scenario.
    pub default_scenario: ScenarioId,
    /// Emulated adapter personality for simulator connections.
    pub personality: PersonalityChoice,
    /// Address the server is bound to.
    pub bind: String,
    /// Simulated per-command latency, so live data moves at a believable rate.
    pub simulator_latency: Duration,
    /// Where model-provider settings are stored.
    pub settings_path: std::path::PathBuf,
    /// Where user-supplied vehicle profiles live, when this build has a
    /// directory for them. `None` disables importing rather than inventing a
    /// location to write somebody else.s YAML into.
    pub profiles_dir: Option<std::path::PathBuf>,
    /// A recorded transcript the simulated connection answers from instead of
    /// the virtual vehicle, so a real session can be opened without the
    /// vehicle. Commands it never recorded answer `NO DATA`.
    pub replay: Option<std::path::PathBuf>,
    /// Which vehicle the simulator is: the 2019 F-250 it was built on, or a
    /// petrol Honda on 29-bit CAN, so a change can be seen against both.
    pub simulated_vehicle: SimulatedVehicle,
    /// Where calibration files are kept: the folder a person puts them in,
    /// and the files that matched a module. `None` when this build has no
    /// place for them, and the calibration routes then say so.
    pub calibrations_dir: Option<std::path::PathBuf>,
    /// How an export reaches the person on a shell with no Downloads folder,
    /// which is a phone. `None` writes exports to Downloads.
    pub handoff: Option<Arc<dyn crate::handoff::FileHandoff>>,
    /// Where the outside look-ups go instead of their real addresses, so a
    /// test can answer them itself. `None` everywhere else.
    pub online_base: Option<String>,
}

/// The vehicles the simulator can be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SimulatedVehicle {
    /// A 2019 F-250 diesel on 11-bit CAN, with a second bus.
    #[default]
    F250,
    /// A 2023 Honda Odyssey, petrol, on 29-bit CAN.
    Odyssey,
    /// A 2004 Toyota, petrol, on the K-line (ISO 9141-2): no CAN at all.
    Toyota2004,
}

impl SimulatedVehicle {
    /// Every vehicle the simulator can be, in the order a list shows them.
    pub const ALL: [SimulatedVehicle; 3] =
        [SimulatedVehicle::F250, SimulatedVehicle::Odyssey, SimulatedVehicle::Toyota2004];

    /// The name a request uses.
    pub fn id(&self) -> &'static str {
        match self {
            SimulatedVehicle::F250 => "f250",
            SimulatedVehicle::Odyssey => "odyssey",
            SimulatedVehicle::Toyota2004 => "toyota",
        }
    }

    /// What it is, for a person picking one.
    pub fn description(&self) -> &'static str {
        match self {
            SimulatedVehicle::F250 => "2019 Ford F-250 diesel: 11-bit CAN, with a second bus",
            SimulatedVehicle::Odyssey => "2023 Honda Odyssey, petrol: 29-bit CAN",
            SimulatedVehicle::Toyota2004 => "2004 Toyota, petrol: the K-line, from before CAN",
        }
    }

    /// The command-line spelling.
    pub fn parse(s: &str) -> Option<SimulatedVehicle> {
        match s.trim().to_ascii_lowercase().as_str() {
            "f250" | "f-250" | "ford" => Some(SimulatedVehicle::F250),
            "odyssey" | "honda" => Some(SimulatedVehicle::Odyssey),
            "toyota" | "kline" | "k-line" => Some(SimulatedVehicle::Toyota2004),
            _ => None,
        }
    }
}

/// What a connect request asks for.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ConnectRequest {
    /// Transport to use. Defaults to how the server was launched.
    pub transport: Option<TransportChoice>,
    /// Serial port name, e.g. `COM5` or `/dev/rfcomm0`.
    pub port: Option<String>,
    /// Simulator scenario name, e.g. `dpf-regen`.
    pub scenario: Option<String>,
    /// Which vehicle the simulator is, e.g. `odyssey`. Defaults to how the
    /// server was launched.
    pub vehicle: Option<String>,
    /// Label recorded on the session.
    pub label: Option<String>,
}

/// What the vehicle is being asked, right now.
///
/// Kept deliberately outside the service mutex. That mutex is the only thing
/// that can serialise vehicle I/O and a full scan holds it for minutes, so
/// every status poll queued behind the scan and the one screen whose job is to
/// say "this is still working" was the first thing to stop answering. That is
/// exactly how a scan that was working came to be reported as a hung one.
///
/// Reading this costs a lock held for the length of a clone.
#[derive(Debug, Clone)]
pub struct Busy {
    /// Plain-language name of the operation, for a person reading a screen.
    pub what: &'static str,
    /// When it took the service lock.
    pub since: std::time::Instant,
}

/// Clears the busy marker however the operation ends, panic included.
struct BusyGuard(Arc<Mutex<Option<Busy>>>);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }
}

/// Everything the handlers share.
#[derive(Clone)]
pub struct AppState {
    /// The active diagnostic service, or `None` when nothing is connected.
    pub service: Arc<Mutex<Option<DiagnosticService>>>,
    /// What that service is doing, readable without waiting for it.
    pub busy: Arc<Mutex<Option<Busy>>>,
    /// The last adapter snapshot that was read while the service was free.
    ///
    /// Nothing in an adapter snapshot — what it is, what it can do, whose
    /// session it belongs to — changes while a scan is running, so answering a
    /// status poll from the last one is accurate rather than merely convenient.
    /// The alternative is what this replaced: the poll blocked on the scan, the
    /// window lost its connection state, and a working scan looked like a
    /// crashed application.
    pub last_adapter: Arc<Mutex<Option<serde_json::Value>>>,
    /// Session history. Available whether or not an adapter is connected.
    pub store: SessionStore,
    /// Decoder set, shared by every session.
    decoders: Arc<std::sync::RwLock<Arc<DecoderSet>>>,
    /// Tool schemas.
    pub tools: Arc<ToolRegistry>,
    /// Where a person's approval is asked for and given.
    ///
    /// Held here, by the routes a person's own interface calls, and handed to
    /// nothing else: not to the tool registry and not to the agent's executor,
    /// which is how neither can come by an approval. Every session's gate is
    /// built to trust this desk and no other.
    pub approvals: Arc<ApprovalDesk>,
    /// Launch configuration.
    pub config: Arc<ServerConfig>,
    /// Model-provider settings. Kept out of the session database on purpose:
    /// that file holds VINs and vehicle history, and an API key has no business
    /// travelling with it.
    pub settings: Arc<aim_agent::SettingsStore>,
    /// The checkup of the connected car, running or finished.
    pub checkup: Arc<Mutex<Option<crate::checkup::Run>>>,
    /// Keeping this device in step with the person's others.
    pub sync: Arc<crate::sync::SyncState>,
    /// How far a full scan has got, readable while it holds the service.
    monitor: Arc<Mutex<Option<Arc<aim_diagnostics::ScanMonitor>>>>,
}

impl AppState {
    /// Build the shared state.
    pub fn new(store: SessionStore, decoders: DecoderSet, config: ServerConfig) -> Self {
        let settings = Arc::new(aim_agent::SettingsStore::new(config.settings_path.clone()));
        let sync = crate::sync::SyncState::new(&store, &settings);
        AppState {
            sync: Arc::new(sync),
            service: Arc::new(Mutex::new(None)),
            busy: Arc::new(Mutex::new(None)),
            last_adapter: Arc::new(Mutex::new(None)),
            store,
            decoders: Arc::new(std::sync::RwLock::new(Arc::new(decoders))),
            tools: Arc::new(ToolRegistry::phase1()),
            approvals: Arc::new(ApprovalDesk::new()),
            settings,
            checkup: Arc::new(Mutex::new(None)),
            monitor: Arc::new(Mutex::new(None)),
            config: Arc::new(config),
        }
    }

    /// The definitions in force: decoders, code descriptions, the settings
    /// catalogue and whatever profiles were loaded over them.
    pub fn decoders(&self) -> Arc<DecoderSet> {
        match self.decoders.read() {
            Ok(set) => Arc::clone(&set),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        }
    }

    /// Read the profiles folder again and put what is there in force.
    ///
    /// A profile used to take effect only when the app next started, so
    /// somebody who had just added a mapping for their car was told to close
    /// the app to see it. Now it is in force for the next connection.
    ///
    /// **A session already connected keeps the definitions it started with.**
    /// That part of the old rule stands: swapping definitions under a live
    /// session would change what a reading means halfway through its record.
    /// Returns how many settings the catalogue held before and holds now.
    pub fn reload_profiles(&self) -> ApiResult<(usize, usize)> {
        let fresh = match &self.config.profiles_dir {
            Some(dir) => DecoderSet::with_profiles(dir),
            None => DecoderSet::generic_obd(),
        }
        .map_err(ApiError::new)?;
        let mut slot = self
            .decoders
            .write()
            .map_err(|_| ApiError::internal("the definitions lock was poisoned"))?;
        let before = slot.features.len();
        let after = fresh.features.len();
        *slot = Arc::new(fresh);
        Ok((before, after))
    }

    /// Run `f` against the active service on a blocking thread.
    ///
    /// Fails with [`ErrorCode::NoActiveSession`] when nothing is connected,
    /// which is a distinct, actionable answer rather than an empty result.
    pub async fn with_service<F, T>(&self, f: F) -> ApiResult<T>
    where
        F: FnOnce(&mut DiagnosticService) -> T + Send + 'static,
        T: Send + 'static,
    {
        self.with_service_named("a request to the vehicle", f).await
    }

    /// As [`AppState::with_service`], naming the operation so anything polling
    /// while it runs can say what is taking the time.
    ///
    /// Worth a separate entry point only for the operations that are slow
    /// enough for somebody to wonder whether they have stopped — a full scan
    /// sweeps 255 addresses and a factory comparison reads every module.
    pub async fn with_service_named<F, T>(&self, what: &'static str, f: F) -> ApiResult<T>
    where
        F: FnOnce(&mut DiagnosticService) -> T + Send + 'static,
        T: Send + 'static,
    {
        let service = Arc::clone(&self.service);
        let busy = Arc::clone(&self.busy);
        tokio::task::spawn_blocking(move || {
            let mut guard = service
                .lock()
                .map_err(|_| ApiError::internal("diagnostic service lock was poisoned"))?;
            // Marked once the lock is held, not before. A request still queued
            // behind somebody else's is not what the vehicle is answering, and
            // reporting it as such would put the wrong name on the wait.
            if let Ok(mut slot) = busy.lock() {
                *slot = Some(Busy { what, since: std::time::Instant::now() });
            }
            let _clear = BusyGuard(Arc::clone(&busy));
            match guard.as_mut() {
                Some(s) => Ok(f(s)),
                None => Err(ApiError::no_session()),
            }
        })
        .await
        .map_err(|e| ApiError::internal(format!("diagnostic task failed: {e}")))?
    }

    /// What the vehicle is being asked and for how long, or `None` if nothing.
    ///
    /// Never waits on the service. This is the answer to "is it stuck?", and a
    /// call that could itself block behind the thing being asked about would be
    /// no answer at all.
    pub fn busy_now(&self) -> Option<(&'static str, u64)> {
        let slot = self.busy.lock().ok()?;
        let b = slot.as_ref()?;
        Some((b.what, b.since.elapsed().as_secs()))
    }

    /// Read something from the active service, but never wait for it.
    ///
    /// `Ok(None)` means nothing is connected. `Err` with
    /// [`ErrorCode::AdapterBusy`] means something is connected and mid-request:
    /// the caller gets that answer immediately instead of joining a queue that
    /// may be minutes long.
    pub async fn peek_service_now<F, T>(&self, f: F) -> ApiResult<Option<T>>
    where
        F: FnOnce(&DiagnosticService) -> T + Send + 'static,
        T: Send + 'static,
    {
        let service = Arc::clone(&self.service);
        tokio::task::spawn_blocking(move || match service.try_lock() {
            Ok(guard) => Ok(guard.as_ref().map(f)),
            Err(std::sync::TryLockError::WouldBlock) => Err(ApiError::new(AimError::new(
                ErrorCode::AdapterBusy,
                "the adapter is mid-request",
            ))),
            Err(std::sync::TryLockError::Poisoned(_)) => {
                Err(ApiError::internal("diagnostic service lock was poisoned"))
            }
        })
        .await
        .map_err(|e| ApiError::internal(format!("diagnostic task failed: {e}")))?
    }

    /// Read something from the active service without requiring one.
    pub async fn peek_service<F, T>(&self, f: F) -> ApiResult<Option<T>>
    where
        F: FnOnce(&DiagnosticService) -> T + Send + 'static,
        T: Send + 'static,
    {
        let service = Arc::clone(&self.service);
        tokio::task::spawn_blocking(move || {
            let guard = service
                .lock()
                .map_err(|_| ApiError::internal("diagnostic service lock was poisoned"))?;
            Ok(guard.as_ref().map(f))
        })
        .await
        .map_err(|e| ApiError::internal(format!("diagnostic task failed: {e}")))?
    }

    /// How far a full scan has got, or `None` when none is running. Never
    /// waits for the scan.
    pub fn scan_progress(&self) -> Option<aim_diagnostics::ScanProgress> {
        self.monitor.lock().ok()?.as_ref()?.progress()
    }

    /// Stop a checkup and any full scan, whoever started it. The adapter is
    /// free once the request on the wire has been answered.
    pub fn stop_checkup(&self) {
        if let Ok(slot) = self.checkup.lock() {
            if let Some(run) = slot.as_ref() {
                run.request_stop();
            }
        }
        if let Ok(slot) = self.monitor.lock() {
            if let Some(monitor) = slot.as_ref() {
                monitor.stop();
            }
        }
    }

    /// The session the last adapter snapshot belonged to: which one is
    /// connected, for a caller that cannot wait for the service to say.
    pub fn last_session(&self) -> Option<String> {
        let slot = self.last_adapter.lock().ok()?;
        slot.as_ref()?["session_id"].as_str().map(String::from)
    }

    /// Open an adapter, start a session and connect.
    ///
    /// Refuses when something is already connected: silently dropping a live
    /// session would orphan its flight recorder mid-scan.
    pub async fn connect(&self, request: ConnectRequest) -> ApiResult<aim_types::ToolResult> {
        let already = self.peek_service(|s| s.state().is_usable()).await?.unwrap_or(false);
        if already {
            return Err(ApiError::new(AimError::new(
                ErrorCode::AdapterBusy,
                "an adapter is already connected; disconnect before connecting again",
            )));
        }

        let config = Arc::clone(&self.config);
        let transport_choice = request.transport.unwrap_or(config.default_transport);
        let scenario = match &request.scenario {
            Some(name) => ScenarioId::parse(name).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "unknown scenario {name:?}; known scenarios are {:?}",
                    ScenarioId::all().map(|s| s.as_str())
                ))
            })?,
            None => config.default_scenario,
        };
        let vehicle = match &request.vehicle {
            Some(name) => SimulatedVehicle::parse(name).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "unknown simulated vehicle {name:?}; known vehicles are {:?}",
                    SimulatedVehicle::ALL.map(|v| v.id())
                ))
            })?,
            None => config.simulated_vehicle,
        };
        let port = request.port.clone().or_else(|| config.default_port.clone());

        // Both hints come from history and neither is trusted: a wrong one costs
        // one attempt and falls through to the full search.
        let known_baud =
            port.as_deref().and_then(|p| self.store.last_baud_for_adapter(p).ok().flatten());
        let mut adapter =
            build_adapter(transport_choice, port.clone(), scenario, vehicle, &config, known_baud)?;

        // A protocol that answered through this adapter before is tried first.
        // Only a reordering: if it does not answer, the full sweep runs exactly
        // as it would have. Worth doing because a failing sweep measured eleven
        // seconds on a real vehicle, and a succeeding one is not free either.
        if let Some(p) = port.as_deref() {
            if let Ok(Some(previous)) = self.store.last_protocol_for_adapter(p) {
                adapter.prefer_protocol(Some(previous));
            }
        }

        let store = self.store.clone();
        let decoders = self.decoders();
        let label = request.label.clone();
        // The same library the calibration routes use, so a model asking
        // through the tool and a person asking on screen search one place.
        let calibrations = self.config.calibration_library();

        // Whatever was found belongs to the car that was connected before.
        if let Ok(mut slot) = self.checkup.lock() {
            *slot = None;
        }
        let monitor_slot = Arc::clone(&self.monitor);
        let service_slot = Arc::clone(&self.service);
        let gate = SafetyGate::phase1().trusting(&self.approvals);
        tokio::task::spawn_blocking(move || {
            let mut service = DiagnosticService::start(adapter, store, decoders, gate, label)
                .map_err(ApiError::new)?;
            service.set_calibration_library(calibrations);
            if let Ok(mut slot) = monitor_slot.lock() {
                *slot = Some(service.scan_monitor());
            }
            let result = service.connect("user:api");
            let mut guard = service_slot
                .lock()
                .map_err(|_| ApiError::internal("diagnostic service lock was poisoned"))?;
            // The service is kept even when connecting failed: its session
            // holds the flight recorder trace of exactly how it failed, which
            // is the most useful thing to have after a failed connection.
            *guard = Some(service);
            Ok(result)
        })
        .await
        .map_err(|e| ApiError::internal(format!("connect task failed: {e}")))?
    }

    /// Disconnect and end the session.
    pub async fn disconnect(&self) -> ApiResult<aim_types::ToolResult> {
        // A scan in progress would keep somebody waiting minutes to unplug.
        self.stop_checkup();
        let result = self.with_service(|s| s.disconnect("user:api")).await?;
        let _ = self.with_service(|s| s.end_session()).await;
        let service = Arc::clone(&self.service);
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut guard) = service.lock() {
                *guard = None;
            }
        })
        .await;
        // What this visit taught is ready to go to the other devices.
        self.sync.wake();
        Ok(result)
    }

    /// A private folder for files on their way in or out: beside the settings,
    /// where nothing else on the machine looks.
    pub fn work_dir(&self) -> std::path::PathBuf {
        self.config.settings_path.with_file_name("sync-work")
    }

    /// Whether a car is connected, answered without waiting for it.
    pub fn is_connected(&self) -> bool {
        match self.service.try_lock() {
            Ok(guard) => guard.is_some(),
            // Somebody is using it, so it is there.
            Err(std::sync::TryLockError::WouldBlock) => true,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().is_some(),
        }
    }
}

fn build_adapter(
    choice: TransportChoice,
    port: Option<String>,
    scenario: ScenarioId,
    vehicle: SimulatedVehicle,
    config: &ServerConfig,
    known_baud: Option<u32>,
) -> ApiResult<Box<dyn DiagnosticAdapter>> {
    match choice {
        TransportChoice::Simulator if config.replay.is_some() => {
            let path = config.replay.as_ref().expect("guarded above");
            let transport =
                aim_simulator::ReplayTransport::from_file(path, aim_simulator::ReplayMode::Lookup)
                    .map_err(|e| {
                        ApiError::bad_request(format!(
                            "cannot replay {}: {}",
                            path.display(),
                            e.message
                        ))
                    })?;
            Ok(Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::fast())))
        }
        TransportChoice::Simulator if vehicle != SimulatedVehicle::F250 => {
            let vehicle = match vehicle {
                SimulatedVehicle::Toyota2004 => {
                    aim_simulator::VirtualVehicle::toyota_2004(scenario)
                }
                _ => aim_simulator::VirtualVehicle::honda_odyssey(scenario),
            };
            let transport = SimulatedTransport::with_vehicle(vehicle, config.personality.build())
                .with_latency(config.simulator_latency);
            Ok(Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::fast())))
        }
        TransportChoice::Simulator => {
            let transport =
                SimulatedTransport::with_personality(scenario, config.personality.build())
                    .with_latency(config.simulator_latency);
            Ok(Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::fast())))
        }
        TransportChoice::Serial => {
            let port = port.ok_or_else(|| {
                ApiError::bad_request(
                    "a serial connection needs a port name; GET /api/v1/adapters/ports lists them",
                )
            })?;
            // A link the shell provides (Bluetooth on Android) is opened by
            // name like a port, and never reaches the serial code: there is
            // no line speed to find on it.
            if let Some(transport) = aim_transport::platform::transport(&port) {
                return Ok(Box::new(Elm327Adapter::new(transport?, Elm327Config::default())));
            }
            build_serial_adapter(&port, known_baud)
        }
    }
}

/// Open a serial adapter, finding its line speed first.
///
/// This used to hardcode the Bluetooth defaults for every serial port. That is
/// invisible over Bluetooth — a virtual COM port ignores baud — but a wired USB
/// cable set to a different speed opens cleanly, accepts every write, and never
/// answers, which surfaces as `adapter_init_failed: ATZ was answered with
/// timeout` and looks exactly like a broken adapter.
#[cfg(feature = "serial")]
fn build_serial_adapter(
    port: &str,
    known_baud: Option<u32>,
) -> ApiResult<Box<dyn DiagnosticAdapter>> {
    use aim_adapter::probe::find_baud;
    use aim_transport::serial::{SerialConfig, SerialTransport};
    use std::time::Duration;

    let port_kind = aim_transport::list_ports()
        .into_iter()
        .find(|p| p.name == port)
        .map(|p| p.kind)
        .unwrap_or(aim_transport::PortKind::Unknown);
    let kind = port_kind.transport_kind();

    let mut config = SerialConfig::for_port(port, kind);

    // Sweep only a port positively identified as a wired cable.
    //
    // This used to sweep anything that was not *known* to be Bluetooth, and
    // `Unknown` is the common case: on Windows the serialport crate reports a
    // paired Bluetooth SPP port as `Unknown` rather than `BluetoothPort`, so
    // every Bluetooth adapter took the wired path. The sweep opens and closes
    // the port six times in a row, and each cycle raises and drops the RFCOMM
    // link - which is exactly the "it connects, then it disconnects" a person
    // sees in the Windows Bluetooth panel, and it leaves the link in a state
    // where the next open reports "the device is not connected".
    //
    // A wrong guess in this direction is cheap: an unrecognised wired cable at
    // a non-default speed simply fails to answer, and the remembered-baud path
    // plus an explicit reconnect still find it. A wrong guess the other way
    // breaks Bluetooth entirely.
    let positively_wired =
        matches!(port_kind, aim_transport::PortKind::Usb | aim_transport::PortKind::Native);
    if positively_wired {
        // A speed this cable answered at before is tried on its own first.
        //
        // Measured: the sweep costs up to 1.2 seconds per candidate across six
        // of them, and a cable running at 500000 - fourth in the list - pays
        // three dead waits on every single connect for an answer that has not
        // changed since the last one. It is also invisible in the flight
        // recorder, because it happens before the recorder exists, which is why
        // an eight-second connect looked like 1.4 seconds of adapter traffic.
        let confirmed = known_baud.and_then(|b| {
            let mut t = SerialTransport::new(SerialConfig::for_port(port, kind).with_baud(b));
            match identify_transport(&mut t, Duration::from_millis(1_200)) {
                Ok(id) if id.responded && id.elm327_compatible => Some(b),
                // Remembered is not current. A different cable on the same port
                // answers at a different speed, so a failed reuse falls through
                // to the full sweep rather than concluding anything.
                _ => None,
            }
        });
        match confirmed {
            Some(b) => {
                tracing::info!(port, baud = b, "reused the line speed this cable answered at");
                config = config.with_baud(b);
            }
            None => {
                if let Ok((_, Some(baud))) = find_baud(port, Duration::from_millis(1_200)) {
                    tracing::info!(port, baud, "serial adapter answered at this line speed");
                    config = config.with_baud(baud);
                }
            }
        }
    }

    let transport = SerialTransport::new(config);
    Ok(Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::default())))
}

#[cfg(not(feature = "serial"))]
fn build_serial_adapter(
    port: &str,
    _known_baud: Option<u32>,
) -> ApiResult<Box<dyn DiagnosticAdapter>> {
    Err(ApiError::new(AimError::new(
        ErrorCode::TransportUnsupported,
        format!("this build has no serial support compiled in; cannot open {port}"),
    )))
}
