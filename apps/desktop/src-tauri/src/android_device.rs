//! What the core asks Android about the phone it is on.
//!
//! The other half is `DevicePlugin.kt` in `gen/android`. The core uses this
//! for syncing between devices: the phone's own name, whether the connection
//! costs by the megabyte, and opening the page where a person signs in, which
//! a webview cannot do itself.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aim_api::sync::DeviceInfo;
use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

/// How long an answer is good for. The screen asks every second while a sync
/// runs, and a phone does not change network that often.
const FRESH: Duration = Duration::from_secs(5);

struct Plugin(PluginHandle<Wry>);

/// The Tauri plugin that registers the Kotlin side.
pub fn init() -> TauriPlugin<Wry> {
    Builder::new("device-info")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.wtfault.scanner", "DevicePlugin")?;
            app.manage(Plugin(handle));
            Ok(())
        })
        .build()
}

/// This phone, as the core sees it. `None` when the plugin did not start.
pub fn info(app: &AppHandle) -> Option<Arc<dyn DeviceInfo>> {
    let handle = app.try_state::<Plugin>()?.0.clone();
    Some(Arc::new(Phone { handle, last: Mutex::new(None) }))
}

#[derive(Debug, Clone, Deserialize)]
struct About {
    name: Option<String>,
    metered: bool,
}

#[derive(Serialize)]
struct Open<'a> {
    url: &'a str,
}

#[derive(Debug, Deserialize)]
struct Ack {}

struct Phone {
    handle: PluginHandle<Wry>,
    last: Mutex<Option<(Instant, About)>>,
}

impl Phone {
    fn about(&self) -> Option<About> {
        let mut last = self.last.lock().ok()?;
        if let Some((_, about)) = last.as_ref().filter(|(at, _)| at.elapsed() < FRESH) {
            return Some(about.clone());
        }
        match self.handle.run_mobile_plugin::<About>("about", ()) {
            Ok(about) => {
                *last = Some((Instant::now(), about.clone()));
                Some(about)
            }
            Err(e) => {
                tracing::warn!(error = %e, "Android would not say about this phone");
                None
            }
        }
    }
}

impl DeviceInfo for Phone {
    fn name(&self) -> Option<String> {
        self.about()?.name
    }

    fn metered(&self) -> bool {
        // Not known is treated as costing money.
        self.about().is_none_or(|a| a.metered)
    }

    fn open_link(&self, url: &str) -> Option<Result<(), String>> {
        let opened = self.handle.run_mobile_plugin::<Ack>("open", Open { url });
        Some(opened.map(|_| ()).map_err(|e| e.to_string()))
    }
}
