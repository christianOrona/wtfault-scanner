//! Serial port discovery.
//!
//! The UI needs a list to show the user. On Windows a paired Bluetooth ELM327
//! appears as an *outgoing* COM port (e.g. `COM5`), which is why Bluetooth
//! discovery here is serial-port discovery: enumerate ports, classify them, and
//! flag the ones that plausibly belong to an OBD adapter.
//!
//! Classification is a *hint only*. Nothing downstream trusts it — the adapter
//! is only ever confirmed by an actual `ATZ`/`ATI` handshake.

use serde::{Deserialize, Serialize};

/// How a port is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    /// USB CDC/FTDI device.
    Usb,
    /// Bluetooth Classic SPP virtual COM port, outgoing. The usable one.
    Bluetooth,
    /// Bluetooth SPP port Windows created for *incoming* connections.
    ///
    /// Pairing an SPP device creates two ports and only one of them talks to
    /// the device. This is the other one: a listening socket for something
    /// connecting to this machine. Opening it succeeds and then every write
    /// times out, which is indistinguishable from a dead adapter unless you
    /// know the two exist.
    BluetoothIncoming,
    /// On-board / PCI serial hardware.
    Native,
    /// Enumerated but unclassifiable.
    Unknown,
}

/// One discovered serial port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortInfo {
    /// OS port name: `COM5`, `/dev/rfcomm0`, `/dev/tty.OBDII-SPPDev`.
    pub name: String,
    /// Attachment type.
    pub kind: PortKind,
    /// USB vendor id, when known.
    pub vid: Option<u16>,
    /// USB product id, when known.
    pub pid: Option<u16>,
    /// Serial number string, when reported.
    pub serial_number: Option<String>,
    /// Manufacturer string, when reported.
    pub manufacturer: Option<String>,
    /// Product string, when reported.
    pub product: Option<String>,
    /// Heuristic: this port *might* be an OBD adapter. Confirmed only by a
    /// successful `ATZ`/`ATI` probe, never by this flag.
    pub likely_obd_adapter: bool,
    /// Why this port is not worth trying, when it is not.
    ///
    /// Present so the interface can say so rather than listing a dead port
    /// beside a live one with nothing to tell them apart.
    #[serde(default)]
    pub unusable_because: Option<String>,
}

impl PortKind {
    /// How this attachment should be recorded in adapter capabilities.
    ///
    /// A port the OS could not classify is reported as `Usb` rather than
    /// guessed at as Bluetooth: the practical difference is that a wired link
    /// has a real line speed to get right, and treating an unknown port as
    /// wired is the assumption that fails safely.
    pub fn transport_kind(&self) -> aim_types::TransportKind {
        match self {
            PortKind::Bluetooth | PortKind::BluetoothIncoming => {
                aim_types::TransportKind::Bluetooth
            }
            PortKind::Usb | PortKind::Native | PortKind::Unknown => aim_types::TransportKind::Usb,
        }
    }
}

impl PortInfo {
    /// Apply the naming heuristic used to set `likely_obd_adapter`.
    ///
    /// Public because the heuristic is part of what the UI shows the user when
    /// it asks them to pick a port, and because it is only a hint: a port is
    /// confirmed to be an adapter by a successful probe, never by its name.
    ///
    /// Bluetooth alone counts only when there is no name to go by, as with a
    /// Windows COM port. A phone lists every paired device by name, and
    /// headphones are not a likely adapter.
    pub fn classify(mut self) -> Self {
        let haystack = format!(
            "{} {} {}",
            self.name.to_ascii_lowercase(),
            self.manufacturer.as_deref().unwrap_or("").to_ascii_lowercase(),
            self.product.as_deref().unwrap_or("").to_ascii_lowercase()
        );
        const ANYWHERE: [&str; 9] = [
            "obd", "vgate", "vlink", "v-link", "viecar", "veepeak", "konnwei", "carista",
            "scantool",
        ];
        // Short enough to sit inside ordinary words ("helmet").
        const WORD_START: [&str; 2] = ["elm", "stn"];
        let named_like_one = ANYWHERE.iter().any(|h| haystack.contains(h))
            || haystack
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|word| WORD_START.iter().any(|h| word.starts_with(h)));
        let nameless_bluetooth = self.kind == PortKind::Bluetooth && self.product.is_none();
        self.likely_obd_adapter = named_like_one || nameless_bluetooth;
        self
    }
}

/// Every link the user could pick: the OS's serial ports, then whatever the
/// shell's platform provider offers (see [`crate::platform`]).
///
/// Returns an empty list when the `serial` feature is disabled (for example in
/// a CI container with no libudev) and no provider is installed. Callers must
/// treat "no ports" as a normal state, not an error.
pub fn list_ports() -> Vec<PortInfo> {
    let mut ports = serial_ports();
    ports.extend(crate::platform::list());
    ports
}

/// Enumerate serial ports visible to the OS.
#[cfg(feature = "serial")]
fn serial_ports() -> Vec<PortInfo> {
    let ports = match serialport::available_ports() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, "serial port enumeration failed");
            return Vec::new();
        }
    };
    ports
        .into_iter()
        .map(|p| {
            let (kind, vid, pid, serial_number, manufacturer, product) = match p.port_type {
                serialport::SerialPortType::UsbPort(info) => (
                    PortKind::Usb,
                    Some(info.vid),
                    Some(info.pid),
                    info.serial_number,
                    info.manufacturer,
                    info.product,
                ),
                serialport::SerialPortType::BluetoothPort => {
                    (PortKind::Bluetooth, None, None, None, None, None)
                }
                serialport::SerialPortType::PciPort => {
                    (PortKind::Native, None, None, None, None, None)
                }
                serialport::SerialPortType::Unknown => {
                    (PortKind::Unknown, None, None, None, None, None)
                }
            };
            PortInfo {
                name: p.port_name,
                kind,
                vid,
                pid,
                serial_number,
                manufacturer,
                product,
                likely_obd_adapter: false,
                unusable_because: None,
            }
            .classify()
        })
        .map(apply_bluetooth_role)
        .collect()
}

/// Correct a Bluetooth SPP port the enumeration could not classify.
///
/// Windows reports both of a paired device's COM ports as `Unknown` with no
/// name, vendor or product, so the two are indistinguishable in a list - and
/// one of them can never talk to the adapter. See [`crate::bluetooth_windows`].
#[cfg(feature = "serial")]
fn apply_bluetooth_role(mut port: PortInfo) -> PortInfo {
    use crate::bluetooth_windows::{spp_roles, SppRole};

    // Looked up once per listing rather than once per port.
    thread_local! {
        static ROLES: std::collections::BTreeMap<String, SppRole> = spp_roles();
    }
    let role = ROLES.with(|r| r.get(&port.name.to_ascii_uppercase()).copied());

    match role {
        Some(SppRole::Outgoing) => {
            port.kind = PortKind::Bluetooth;
            if port.product.is_none() {
                port.product = Some(String::from("Bluetooth serial (outgoing)"));
            }
            // A paired SPP device is a plausible adapter; the probe still
            // decides.
            port.likely_obd_adapter = true;
        }
        Some(SppRole::Incoming) => {
            port.kind = PortKind::BluetoothIncoming;
            port.product = Some(String::from("Bluetooth serial (incoming)"));
            port.likely_obd_adapter = false;
            port.unusable_because = Some(String::from(
                "This is the incoming half of a Bluetooth pairing - it waits for something to \
                 connect to this computer, and never reaches your adapter. Windows always \
                 creates one alongside the outgoing port. Pick the other one.",
            ));
        }
        None => {}
    }
    port
}

/// Enumerate serial ports — stub used when the `serial` feature is off.
#[cfg(not(feature = "serial"))]
fn serial_ports() -> Vec<PortInfo> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str, kind: PortKind, product: Option<&str>) -> PortInfo {
        PortInfo {
            name: name.into(),
            kind,
            vid: None,
            pid: None,
            serial_number: None,
            manufacturer: None,
            product: product.map(String::from),
            likely_obd_adapter: false,
            unusable_because: None,
        }
        .classify()
    }

    #[test]
    fn a_nameless_bluetooth_port_is_a_candidate() {
        // On Windows this is the paired ELM327's outgoing COM port.
        assert!(port("COM5", PortKind::Bluetooth, None).likely_obd_adapter);
    }

    #[test]
    fn a_named_bluetooth_device_is_judged_by_its_name() {
        let paired = |name| port("bt:00:11:22:33:44:55", PortKind::Bluetooth, Some(name));
        for adapter in [
            "OBDLink MX+ 53784",
            "OBDII",
            "ELM327",
            "V-LINK",
            "Android-Vlink",
            "Viecar",
            "VEEPEAK",
            "KONNWEI",
        ] {
            assert!(paired(adapter).likely_obd_adapter, "{adapter}");
        }
        for other in [
            "Aeropex by AfterShokz",
            "smartBox-1234",
            "MONSTER RR270",
            "HandsFreeLink",
            "DESKTOP-PC",
            "Bike Helmet",
            "unnamed device",
        ] {
            assert!(!paired(other).likely_obd_adapter, "{other}");
        }
    }

    #[test]
    fn product_strings_are_matched_case_insensitively() {
        assert!(port("COM3", PortKind::Usb, Some("OBDLink EX")).likely_obd_adapter);
        assert!(port("/dev/ttyUSB0", PortKind::Usb, Some("ELM327 v1.5")).likely_obd_adapter);
        assert!(port("/dev/tty.OBDII-SPPDev", PortKind::Unknown, None).likely_obd_adapter);
    }

    #[test]
    fn ordinary_serial_hardware_is_not_flagged() {
        assert!(!port("/dev/ttyS0", PortKind::Native, None).likely_obd_adapter);
        assert!(!port("COM1", PortKind::Usb, Some("USB Serial Device")).likely_obd_adapter);
    }

    #[test]
    fn enumeration_never_panics() {
        let _ = list_ports();
    }

    #[test]
    fn a_wired_port_is_never_mistaken_for_a_bluetooth_one() {
        // Only Bluetooth ports may be treated as Bluetooth. Everything else is
        // wired, and a wired link has a line speed that has to be got right —
        // so an unclassifiable port is treated as wired, which is the
        // assumption that fails safely.
        assert_eq!(PortKind::Bluetooth.transport_kind(), aim_types::TransportKind::Bluetooth);
        for k in [PortKind::Usb, PortKind::Native, PortKind::Unknown] {
            assert_eq!(k.transport_kind(), aim_types::TransportKind::Usb, "{k:?}");
        }
    }
}
