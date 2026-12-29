//! Which daemon on this computer the app belongs to, read from the files the daemon keeps in its
//! home, and the version it reports. This never starts or stops a daemon.

use super::paths;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn daemon_home() -> PathBuf {
    let configured = std::env::var("PASEO_HOME").unwrap_or_default();
    match configured.as_str() {
        "~" => paths::home(),
        path if path.trim().is_empty() => paths::home().join(".paseo"),
        path => match path.strip_prefix("~/") {
            Some(rest) => paths::home().join(rest),
            None => path.into(),
        },
    }
}

/// A process id and when it took the lock, which together name one start of a daemon.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub pid: i64,
    pub started_at: String,
}

/// A daemon that runs, as its lock file describes it.
#[derive(Clone, Debug)]
pub struct Instance {
    pub identity: Identity,
    /// Null until the daemon accepts connections.
    pub listen: Option<String>,
    pub owner_endpoint: Option<String>,
    pub server_id: Option<String>,
    hostname: Option<String>,
    desktop_managed: bool,
}

impl Instance {
    /// The daemon whose lock is in `home`, if its process runs.
    pub fn read(home: &Path) -> Result<Option<Self>, String> {
        let Some(lock) = read_lock(&home.join("paseo.pid"))?.filter(is_running) else {
            return Ok(None);
        };
        let text = |name: &str| lock[name].as_str().map(str::to_string);
        let mut instance = Self {
            identity: identity(&lock),
            listen: text("listen"),
            owner_endpoint: text("ownerEndpoint").filter(|path| !path.is_empty()),
            server_id: text("serverId"),
            hostname: text("hostname"),
            desktop_managed: lock["desktopManaged"] == true,
        };
        if instance.owner_endpoint.is_none() && instance.listen.is_some() {
            instance.owner_endpoint = instance.worker_owner_endpoint(home);
        }
        Ok(Some(instance))
    }

    /// A supervisor from before v0.22 does not name its worker's owner endpoint. The worker writes
    /// it to a file of its own.
    fn worker_owner_endpoint(&self, home: &Path) -> Option<String> {
        let record = std::fs::read(home.join("worker-owner-endpoint.json")).ok()?;
        let record: Value = serde_json::from_slice(&record).ok()?;
        let belongs = record["supervisorPid"].as_i64() == Some(self.identity.pid)
            && self.server_id.is_some()
            && record["serverId"].as_str() == self.server_id.as_deref()
            && is_running(&record);
        belongs.then(|| record["ownerEndpoint"].as_str().map(str::to_string))?
    }

    /// The version the running daemon reports, or none when it does not answer the app.
    pub fn version(&self) -> Option<String> {
        let body = self.request("/api/status").ok()?;
        let status: Value = serde_json::from_str(&body).ok()?;
        status["version"].as_str().map(str::to_string)
    }

    fn request(&self, path: &str) -> std::io::Result<String> {
        const LIMIT: Option<Duration> = Some(Duration::from_millis(1500));
        let listen = self.listen.as_deref().unwrap_or_default();
        let endpoint = self.owner_endpoint.as_deref().unwrap_or(listen);
        let endpoint = endpoint.strip_prefix("unix://").unwrap_or(endpoint);
        if endpoint.starts_with('/') {
            let stream = std::os::unix::net::UnixStream::connect(endpoint)?;
            stream.set_read_timeout(LIMIT)?;
            stream.set_write_timeout(LIMIT)?;
            return exchange(stream, path);
        }
        // A daemon that listens on every address is reached through the loopback one.
        let endpoint = endpoint.replace("0.0.0.0:", "127.0.0.1:");
        let endpoint = endpoint.replace("[::]:", "[::1]:");
        let stream = std::net::TcpStream::connect(endpoint)?;
        stream.set_read_timeout(LIMIT)?;
        stream.set_write_timeout(LIMIT)?;
        exchange(stream, path)
    }
}

/// The body of a plain HTTP answer, or an error for a status other than 200.
fn exchange(mut stream: impl Read + Write, path: &str) -> std::io::Result<String> {
    let request = format!("GET {path} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    match answer.split_once("\r\n\r\n") {
        Some((head, body)) if head.split(' ').nth(1) == Some("200") => Ok(body.to_string()),
        _ => Err(std::io::ErrorKind::InvalidData.into()),
    }
}

/// What the app shows about the daemon in `home`. `owned` says whether this session of the app
/// launched it.
pub fn describe(home: &Path, owned: impl Fn(&Identity) -> bool) -> Value {
    let (instance, error) = match Instance::read(home) {
        Ok(instance) => (instance, None),
        Err(error) => (None, Some(error)),
    };
    let Some(instance) = instance else {
        return json!({
            "serverId": "",
            "status": if error.is_some() { "errored" } else { "stopped" },
            "listen": null,
            "hostname": null,
            "pid": null,
            "home": home,
            "version": null,
            "desktopManaged": false,
            "ownedByDesktop": false,
            "startedAt": null,
            "error": error,
        });
    };
    let running = instance.listen.is_some();
    json!({
        "serverId": instance.server_id.as_deref().unwrap_or_default(),
        "status": if running { "running" } else { "starting" },
        "listen": instance.listen,
        "ownerEndpoint": instance.owner_endpoint,
        "hostname": instance.hostname.as_ref().filter(|_| running),
        "pid": instance.identity.pid,
        "home": home,
        "version": running.then(|| instance.version()).flatten(),
        "desktopManaged": instance.desktop_managed,
        "ownedByDesktop": owned(&instance.identity),
        "startedAt": instance.identity.started_at,
        "error": null,
    })
}

fn identity(lock: &Value) -> Identity {
    Identity {
        pid: lock["pid"].as_i64().unwrap_or_default(),
        started_at: lock["startedAt"].as_str().unwrap_or_default().to_string(),
    }
}

/// Removes a lock whose daemon is gone while another program has its process id. A supervisor would
/// take that program for the daemon and refuse to start.
pub fn release_abandoned_lock(home: &Path) {
    if let Ok(Some(lock)) = read_lock(&home.join("paseo.pid")) {
        if !is_running(&lock) {
            release_lock(home, &identity(&lock));
        }
    }
}

/// Removes the lock of a daemon that ended without removing it. The lock of another daemon stays.
pub fn release_lock(home: &Path, ended: &Identity) {
    let path = home.join("paseo.pid");
    if let Ok(Some(lock)) = read_lock(&path) {
        if identity(&lock) == *ended {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The supervisor writes its lock right after it creates the file, so a file that is empty or cut
/// off is read again.
fn read_lock(path: &Path) -> Result<Option<Value>, String> {
    let mut last = String::new();
    for _ in 0..10 {
        match std::fs::read_to_string(path) {
            Ok(text) if text.is_empty() => last.clear(),
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(lock) if has_lock_shape(&lock) => return Ok(Some(lock)),
                Ok(_) => last = "Invalid lock shape".into(),
                Err(error) => last = error.to_string(),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => last = error.to_string(),
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if last.is_empty() {
        return Ok(None);
    }
    Err(format!(
        "Cannot read daemon state at {}: {last}",
        path.display()
    ))
}

fn has_lock_shape(lock: &Value) -> bool {
    let optional =
        |name: &str, valid: fn(&Value) -> bool| lock.get(name).is_none_or(|value| valid(value));
    lock["pid"].as_i64().is_some_and(|pid| pid > 0)
        && lock["startedAt"].is_string()
        && lock["hostname"].is_string()
        && lock["uid"].is_number()
        && lock
            .get("listen")
            .is_some_and(|listen| listen.is_null() || listen.is_string())
        && optional("serverId", |id| id.is_null() || id.is_string())
        && optional("ownerEndpoint", Value::is_string)
        && optional("desktopManaged", Value::is_boolean)
}

/// A process id alone does not name the daemon: after a restart of the computer the same number
/// belongs to something else. So a lock from before this start of the computer is abandoned, and
/// so is one that is older than the process with its number.
fn is_running(lock: &Value) -> bool {
    let pid = lock["pid"].as_i64().unwrap_or_default() as libc::pid_t;
    let locked = lock["startedAt"]
        .as_str()
        .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
        .map(|time| time.timestamp());
    let older_than =
        |start: Option<i64>| matches!((locked, start), (Some(a), Some(b)) if a < b - 5);
    process_exists(pid) && !older_than(boot_time()) && !older_than(process_start(pid))
}

pub fn process_exists(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    let signalled = unsafe { libc::kill(pid, 0) };
    signalled == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// When a process of this user started, in seconds since 1970.
#[cfg(target_os = "macos")]
fn process_start(pid: libc::pid_t) -> Option<i64> {
    let mut information: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&information) as libc::c_int;
    // SAFETY: the kernel writes at most `size` bytes into `information`.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut information as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (written == size).then_some(information.pbi_start_tvsec as i64)
}

#[cfg(not(target_os = "macos"))]
fn process_start(_pid: libc::pid_t) -> Option<i64> {
    None
}

/// When the computer started, in seconds since 1970.
#[cfg(target_os = "macos")]
fn boot_time() -> Option<i64> {
    let mut time: libc::timeval = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of_val(&time);
    // SAFETY: the kernel writes at most `size` bytes into `time`.
    let failed = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&mut time as *mut libc::timeval).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (failed == 0).then_some(time.tv_sec)
}

#[cfg(not(target_os = "macos"))]
fn boot_time() -> Option<i64> {
    let uptime = std::fs::read_to_string("/proc/uptime").ok()?;
    let seconds: f64 = uptime.split(' ').next()?.parse().ok()?;
    Some(chrono::Utc::now().timestamp() - seconds as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(home: &Path) -> Value {
        describe(home, |_| false)
    }

    fn home(lock: Option<Value>) -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        if let Some(lock) = lock {
            std::fs::write(home.path().join("paseo.pid"), lock.to_string()).unwrap();
        }
        home
    }

    fn lock(pid: u32, started: chrono::DateTime<chrono::Utc>, listen: Value) -> Value {
        json!({
            "pid": pid, "startedAt": started.to_rfc3339(), "hostname": "Mac", "uid": 501,
            "listen": listen, "serverId": "srv_test", "desktopManaged": true,
        })
    }

    #[test]
    fn reports_the_daemon_whose_process_runs() {
        let now = chrono::Utc::now();
        let own = std::process::id();
        let running = status(home(Some(lock(own, now, "/nowhere".into()))).path());
        assert_eq!(running["status"], "running");
        assert_eq!(running["serverId"], "srv_test");
        assert_eq!(running["desktopManaged"], true);
        assert_eq!(running["ownedByDesktop"], false);

        let starting = status(home(Some(lock(own, now, Value::Null))).path());
        assert_eq!(starting["status"], "starting");
        assert_eq!(starting["hostname"], Value::Null);
        let owned = describe(home(Some(lock(own, now, Value::Null))).path(), |identity| {
            identity.pid == i64::from(own)
        });
        assert_eq!(owned["ownedByDesktop"], true);
    }

    #[test]
    fn asks_the_daemon_for_its_version_over_the_endpoint_its_worker_wrote() {
        let now = chrono::Utc::now();
        let own = std::process::id();
        let folder = home(Some(lock(own, now, "127.0.0.1:1".into())));
        let socket = folder.path().join("owner.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let record = json!({
            "pid": own, "supervisorPid": own, "serverId": "srv_test",
            "ownerEndpoint": socket, "startedAt": now.to_rfc3339(),
        });
        std::fs::write(
            folder.path().join("worker-owner-endpoint.json"),
            record.to_string(),
        )
        .unwrap();
        let daemon = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let length = stream.read(&mut request).unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: json\r\n\r\n{\"version\":\"1.2.3\"}")
                .unwrap();
            String::from_utf8_lossy(&request[..length]).into_owned()
        });
        let running = status(folder.path());
        assert!(daemon.join().unwrap().starts_with("GET /api/status "));
        assert_eq!(running["version"], "1.2.3");
        assert_eq!(running["ownerEndpoint"], json!(socket));
    }

    #[test]
    fn releases_only_the_lock_of_the_daemon_that_ended() {
        let now = chrono::Utc::now();
        let folder = home(Some(lock(7, now, Value::Null)));
        let path = folder.path().join("paseo.pid");
        let mut ended = Identity {
            pid: 7,
            started_at: "another start".into(),
        };
        release_lock(folder.path(), &ended);
        assert!(path.exists());
        ended.started_at = now.to_rfc3339();
        release_lock(folder.path(), &ended);
        assert!(!path.exists());
    }

    #[test]
    fn a_process_that_took_over_the_number_is_not_the_daemon() {
        let mut other = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let earlier = chrono::Utc::now() - chrono::Duration::seconds(60);
        let folder = home(Some(lock(other.id(), earlier, "127.0.0.1:1".into())));
        assert_eq!(status(folder.path())["status"], "stopped");
        release_abandoned_lock(folder.path());
        assert!(!folder.path().join("paseo.pid").exists());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn a_lock_file_left_empty_names_no_daemon() {
        let folder = home(None);
        std::fs::write(folder.path().join("paseo.pid"), "").unwrap();
        assert_eq!(status(folder.path())["status"], "stopped");
    }

    #[test]
    fn a_missing_dead_or_older_daemon_is_stopped() {
        let now = chrono::Utc::now();
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        for lock in [
            None,
            Some(lock(ended.id(), now, "127.0.0.1:1".into())),
            Some(lock(
                std::process::id(),
                now - chrono::Duration::days(3650),
                "127.0.0.1:1".into(),
            )),
        ] {
            let stopped = status(home(lock).path());
            assert_eq!(stopped["status"], "stopped");
            assert_eq!(stopped["serverId"], "");
            assert_eq!(stopped["pid"], Value::Null);
        }
    }

    #[test]
    fn a_broken_lock_is_an_error() {
        let broken = status(home(Some(json!({ "pid": "x" }))).path());
        assert_eq!(broken["status"], "errored");
        assert!(broken["error"].as_str().unwrap().contains("Invalid lock"));
    }
}
