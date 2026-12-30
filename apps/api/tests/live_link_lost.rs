//! Live readings end when the link to the adapter does.
//!
//! On a real truck the Bluetooth adapter went to sleep a minute after the
//! engine was switched off. The app gave up reconnecting, and the live stream
//! went on asking twice a second for five and a half minutes: 265 failed reads
//! in the recording of a vehicle nobody was connected to.

use aim_adapter::{Elm327Adapter, Elm327Config};
use aim_api::state::{PersonalityChoice, ServerConfig, TransportChoice};
use aim_api::AppState;
use aim_decoders::DecoderSet;
use aim_diagnostics::DiagnosticService;
use aim_safety::SafetyGate;
use aim_session::SessionStore;
use aim_simulator::{ScenarioId, SimulatedTransport};
use aim_transport::{Transport, TransportStats};
use aim_types::{AimError, AimResult, ErrorCode, EventKind, SessionId, TransportKind};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

/// A simulated truck whose adapter can be switched off mid-sentence.
struct Unpluggable {
    inner: SimulatedTransport,
    gone: Arc<AtomicBool>,
}

impl Unpluggable {
    fn check(&self) -> AimResult<()> {
        if self.gone.load(Ordering::SeqCst) {
            return Err(AimError::new(ErrorCode::TransportDisconnected, "the link closed"));
        }
        Ok(())
    }
}

impl Transport for Unpluggable {
    fn kind(&self) -> TransportKind {
        self.inner.kind()
    }
    fn descriptor(&self) -> String {
        self.inner.descriptor()
    }
    fn open(&mut self) -> AimResult<()> {
        self.check()?;
        self.inner.open()
    }
    fn close(&mut self) -> AimResult<()> {
        self.inner.close()
    }
    fn is_open(&self) -> bool {
        self.inner.is_open()
    }
    fn write_all(&mut self, data: &[u8]) -> AimResult<()> {
        self.check()?;
        self.inner.write_all(data)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> AimResult<usize> {
        self.check()?;
        self.inner.read(buf, timeout)
    }
    fn flush_input(&mut self) -> AimResult<()> {
        self.inner.flush_input()
    }
    fn stats(&self) -> TransportStats {
        self.inner.stats()
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A connected truck, a live socket to it, and the switch that cuts the link.
struct Bench {
    socket: Socket,
    gone: Arc<AtomicBool>,
    store: SessionStore,
    session: SessionId,
    _dir: tempfile::TempDir,
}

impl Bench {
    async fn start() -> Bench {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("session.sqlite")).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let config = ServerConfig {
            default_transport: TransportChoice::Simulator,
            default_port: None,
            default_scenario: ScenarioId::Driving,
            personality: PersonalityChoice::Clone,
            bind: addr.to_string(),
            simulator_latency: Duration::ZERO,
            online_base: None,
            settings_path: dir.path().join("providers.json"),
            profiles_dir: Some(dir.path().join("profiles")),
            replay: None,
            simulated_vehicle: Default::default(),
            calibrations_dir: Some(dir.path().join("calibrations")),
            handoff: None,
        };
        let state = AppState::new(store.clone(), DecoderSet::generic_obd().unwrap(), config);

        let gone = Arc::new(AtomicBool::new(false));
        let transport = Unpluggable {
            inner: SimulatedTransport::new(ScenarioId::Driving),
            gone: Arc::clone(&gone),
        };
        let adapter = Box::new(Elm327Adapter::new(Box::new(transport), Elm327Config::fast()));
        let mut service = DiagnosticService::start(
            adapter,
            store.clone(),
            state.decoders(),
            SafetyGate::phase1(),
            None,
        )
        .unwrap();
        assert!(service.connect("user:test").success);
        assert!(service.scan_modules("user:test").success);
        let session = service.session_id().clone();
        *state.service.lock().unwrap() = Some(service);

        let app = aim_api::router(state);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let (socket, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/live")).await.unwrap();
        let mut bench = Bench { socket, gone, store, session, _dir: dir };
        assert_eq!(bench.next().await["type"], "hello");
        bench
    }

    async fn subscribe(&mut self, module: &str) {
        let command = json!({
            "type": "subscribe",
            "module": module,
            "signals": ["engine_rpm", "coolant_temp"],
            "interval_ms": 50,
        });
        self.socket.send(Message::Text(command.to_string().into())).await.unwrap();
        assert_eq!(self.next().await["type"], "subscribed");
    }

    async fn next(&mut self) -> Value {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(10), self.socket.next())
                .await
                .expect("timed out waiting for a frame");
            if let Some(Ok(Message::Text(t))) = frame {
                return serde_json::from_str(&t).unwrap();
            }
            assert!(matches!(frame, Some(Ok(_))), "the socket should stay open: {frame:?}");
        }
    }

    /// How many live reads the recording holds.
    fn reads(&self) -> usize {
        self.store
            .events_since(&self.session, 0, 5000)
            .unwrap()
            .iter()
            .filter(
                |e| matches!(&e.kind, EventKind::ToolInvoked { tool, .. } if tool == "read_live_data"),
            )
            .count()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_link_stops_the_stream_and_says_why() {
    let mut bench = Bench::start().await;
    bench.subscribe("ECU_7E8").await;
    let sample = bench.next().await;
    assert_eq!(sample["result"]["success"], true, "{sample}");

    bench.gone.store(true, Ordering::SeqCst);

    // A sample already on its way may still arrive. What must follow is the
    // reason, then word that sampling has stopped.
    let mut frame = bench.next().await;
    for _ in 0..3 {
        if frame["type"] != "sample" {
            break;
        }
        frame = bench.next().await;
    }
    assert_eq!(frame["type"], "error", "still sampling a link that is gone: {frame}");
    assert_eq!(frame["error"]["code"], "transport_disconnected", "{frame}");
    assert_eq!(bench.next().await["type"], "unsubscribed");

    // Ten intervals later, nothing more has been asked.
    let reads = bench.reads();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(bench.reads(), reads, "reads went on after the link was lost");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_reading_over_a_working_link_does_not_stop_the_stream() {
    let mut bench = Bench::start().await;
    bench.subscribe("ECU_NOT_THERE").await;
    for _ in 0..3 {
        let frame = bench.next().await;
        assert_eq!(frame["type"], "sample", "{frame}");
        assert_eq!(frame["result"]["success"], false, "{frame}");
    }
}
