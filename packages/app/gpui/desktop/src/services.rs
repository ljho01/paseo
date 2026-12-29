#[cfg(target_os = "macos")]
use crate::TransportEvent;
use crate::{NativePaseoDesktopEvents, NativePaseoDesktopSpec, StoredValue};
use rn_gpui_module::{ArrayBuffer, HostId, ModuleError};
use std::io::Read;

#[cfg(target_os = "macos")]
mod app_info;
mod attachments;
mod commands;
pub mod compression;
#[cfg(target_os = "macos")]
pub mod daemon;
#[cfg(target_os = "macos")]
mod daemon_runtime;
#[cfg(target_os = "macos")]
mod daemon_status;
#[cfg(target_os = "macos")]
mod dialogs;
#[cfg(target_os = "macos")]
mod dock;
#[cfg(target_os = "macos")]
mod editors;
#[cfg(target_os = "macos")]
mod idle;
#[cfg(target_os = "macos")]
mod integrations;
#[cfg(target_os = "macos")]
pub mod launch;
#[cfg(target_os = "macos")]
mod local_transport;
pub mod locale;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod login_shell;
pub mod logs;
#[cfg(target_os = "macos")]
pub mod migration;
pub mod paths;
#[cfg(target_os = "macos")]
mod power;
mod protocols;
#[cfg(target_os = "macos")]
mod quit;
#[cfg(target_os = "macos")]
pub mod recovery;
pub mod replica_database;
mod settings;
mod skill_selection;
#[cfg(target_os = "macos")]
mod ssh;
mod storage;
#[cfg(target_os = "macos")]
pub mod updates;
#[cfg(target_os = "macos")]
pub mod windows;

pub struct PaseoDesktop {
    /// The window whose JavaScript this answers.
    window: HostId,
}

impl NativePaseoDesktopSpec for PaseoDesktop {
    fn new(events: NativePaseoDesktopEvents) -> Self {
        let window = events.host();
        attachments::loading(window);
        let stored = events.clone();
        storage::listen(window, move |key, value| {
            stored.on_storage_changed(StoredValue {
                key: key.into(),
                value: value.map(Into::into),
            });
        });
        #[cfg(target_os = "macos")]
        {
            power::release_all(window);
            quit::install(window, events.clone());
            let progress = events.clone();
            updates::listen(window, move |download| {
                progress.on_update_progress(download)
            });
            local_transport::listen(window, move |session, event| match event {
                local_transport::Event::Binary(bytes) => {
                    events.on_transport_bytes(transport_bytes(session, &bytes));
                }
                event => events.on_transport_event(transport_event(session, event)),
            });
        }
        Self { window }
    }
    fn timezone(&self) -> Result<String, ModuleError> {
        if let Ok(zone) = std::env::var("TZ") {
            let trimmed = zone.trim();
            if !trimmed.is_empty() {
                if let Some(path) = trimmed.strip_prefix(':') {
                    if let Some(iana) = zoneinfo_name(std::path::Path::new(path)) {
                        return Ok(iana);
                    }
                    if let Ok(target) = std::fs::read_link(path) {
                        if let Some(iana) = zoneinfo_name(&target) {
                            return Ok(iana);
                        }
                    }
                }
                return Ok(trimmed.trim_start_matches(':').into());
            }
        }
        if let Ok(path) = std::fs::read_link("/etc/localtime") {
            if let Some(iana) = zoneinfo_name(&path) {
                return Ok(iana);
            }
        }
        Ok(std::fs::read_to_string("/etc/timezone")
            .map(|s| s.trim().into())
            .unwrap_or_else(|_| "UTC".into()))
    }
    fn languages(&self) -> Result<Vec<String>, ModuleError> {
        Ok(locale::languages())
    }
    fn host(&self) -> Result<Option<String>, ModuleError> {
        #[cfg(target_os = "macos")]
        return Ok(Some(windows::describe(self.window).to_string()));
        #[cfg(not(target_os = "macos"))]
        Ok(None)
    }
    async fn invoke(&self, command: String, args: String) -> Result<String, ModuleError> {
        commands::run(self.window, command, args)
            .await
            .map_err(ModuleError::new)
    }
    #[cfg(target_os = "macos")]
    async fn send_transport_text(&self, session: String, text: String) -> Result<(), ModuleError> {
        local_transport::send(&session, local_transport::Payload::Text(text))
            .map_err(ModuleError::new)
    }
    #[cfg(target_os = "macos")]
    async fn send_transport_binary(
        &self,
        session: String,
        bytes: ArrayBuffer,
    ) -> Result<(), ModuleError> {
        local_transport::send(&session, local_transport::Payload::Binary(bytes.into_vec()))
            .map_err(ModuleError::new)
    }
    #[cfg(not(target_os = "macos"))]
    async fn send_transport_text(&self, _: String, _: String) -> Result<(), ModuleError> {
        Err(ModuleError::new("No desktop shell"))
    }
    #[cfg(not(target_os = "macos"))]
    async fn send_transport_binary(&self, _: String, _: ArrayBuffer) -> Result<(), ModuleError> {
        Err(ModuleError::new("No desktop shell"))
    }
    fn wait_for_saving_on_quit(&self) {
        #[cfg(target_os = "macos")]
        quit::wait_for_saving(self.window);
    }
    fn ready_to_quit(&self) {
        #[cfg(target_os = "macos")]
        quit::saved(self.window);
    }
    async fn store(&self, key: String, value: Option<String>) -> Result<(), ModuleError> {
        let change = match value {
            Some(value) => storage::Change::Set(key, value),
            None => storage::Change::Remove(key),
        };
        storage::change(self.window, change)
            .await
            .map_err(ModuleError::new)
    }
    async fn clear_storage(&self) -> Result<(), ModuleError> {
        storage::change(self.window, storage::Change::Clear)
            .await
            .map_err(ModuleError::new)
    }
    fn watch_storage(&self, key: String) {
        storage::watch(self.window, key);
    }
    fn log(&self, level: String, message: String) {
        logs::write(&level, &message);
    }
    fn sha256(&self, text: String) -> Result<String, ModuleError> {
        use sha2::{Digest, Sha256};
        Ok(format!("{:x}", Sha256::digest(text.as_bytes())))
    }
    fn random_bytes(&self, length: f64) -> Result<Vec<f64>, ModuleError> {
        if !length.is_finite() || length < 0.0 || length > 65536.0 || length.fract() != 0.0 {
            return Err(ModuleError::new("Invalid random byte count"));
        }
        let mut bytes = vec![0u8; length as usize];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut source| source.read_exact(&mut bytes))
            .map_err(|error| ModuleError::new(error.to_string()))?;
        Ok(bytes.into_iter().map(f64::from).collect())
    }
}

#[cfg(target_os = "macos")]
impl quit::Listener for NativePaseoDesktopEvents {
    fn will_quit(&self) {
        self.on_will_quit();
    }
    fn waits_for_daemon(&self) {
        self.on_quitting();
    }
}

/// See `onTransportBytes`. A session ID has at most 128 characters.
#[cfg(target_os = "macos")]
fn transport_bytes(session: &str, message: &[u8]) -> ArrayBuffer {
    let mut bytes = Vec::with_capacity(1 + session.len() + message.len());
    bytes.push(session.len() as u8);
    bytes.extend_from_slice(session.as_bytes());
    bytes.extend_from_slice(message);
    bytes.into()
}

#[cfg(target_os = "macos")]
fn transport_event(session: &str, event: local_transport::Event) -> TransportEvent {
    use local_transport::Event;
    let mut sent = TransportEvent {
        session_id: session.into(),
        kind: "message".into(),
        text: None,
        code: None,
        reason: None,
        error: None,
    };
    match event {
        Event::Open => sent.kind = "open".into(),
        Event::Text(text) => sent.text = Some(text),
        Event::Binary(_) => unreachable!("sent as bytes"),
        Event::Close { code, reason } => {
            sent.kind = "close".into();
            sent.code = Some(code.into());
            sent.reason = Some(reason);
        }
        Event::Error(error) => {
            sent.kind = "error".into();
            sent.error = Some(error);
        }
    }
    sent
}

fn zoneinfo_name(path: &std::path::Path) -> Option<String> {
    path.to_string_lossy()
        .split_once("/zoneinfo/")
        .map(|(_, zone)| zone.trim().to_owned())
        .filter(|zone| !zone.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crypto_matches_sha256_and_bounds_random_requests() {
        let service = PaseoDesktop {
            window: HostId::FIRST,
        };
        assert_eq!(
            service.sha256("abc".into()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(service.random_bytes(32.0).unwrap().len(), 32);
        assert!(service.random_bytes(65537.0).is_err());
        assert!(service.random_bytes(-1.0).is_err());
    }
}
