//! A connection to the daemon of another computer through the user's own `ssh`, with their keys,
//! config and agent. Its standard streams carry the bytes, so no port opens on this computer.

use super::{daemon_runtime, login_shell};
use serde_json::Value;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEFAULT_DAEMON_PORT: u16 = 6767;
const STDERR_LIMIT: usize = 8192;

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub host: String,
    port: Option<u16>,
    daemon_port: Option<u16>,
}

impl Target {
    pub fn parse(value: &Value) -> Result<Self, String> {
        let host = value["host"].as_str().unwrap_or_default().trim();
        if host.is_empty() {
            return Err("SSH host is required".into());
        }
        // A host that starts with a dash would be an option of `ssh`.
        if host.contains(char::is_whitespace) || host.starts_with('-') {
            return Err("SSH host is invalid".into());
        }
        Ok(Self {
            host: host.into(),
            port: port(value, "sshPort", "SSH port")?,
            daemon_port: port(value, "daemonPort", "Daemon port")?,
        })
    }

    fn arguments(&self) -> Vec<String> {
        let mut arguments: Vec<String> = [
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ExitOnForwardFailure=yes",
        ]
        .map(String::from)
        .into();
        if let Some(port) = self.port {
            arguments.extend(["-p".into(), port.to_string()]);
        }
        let daemon_port = self.daemon_port.unwrap_or(DEFAULT_DAEMON_PORT);
        arguments.extend([
            "-W".into(),
            format!("127.0.0.1:{daemon_port}"),
            self.host.clone(),
        ]);
        arguments
    }
}

fn port(value: &Value, name: &str, label: &str) -> Result<Option<u16>, String> {
    let Some(value) = value.get(name) else {
        return Ok(None);
    };
    match value.as_f64() {
        Some(port) if port.fract() == 0.0 && (1.0..=65535.0).contains(&port) => {
            Ok(Some(port as u16))
        }
        _ => Err(format!("{label} must be between 1 and 65535.")),
    }
}

pub struct Tunnel {
    child: Mutex<Option<Child>>,
    /// The end of what `ssh` wrote to its error stream, which explains a failure.
    stderr: Arc<Mutex<Vec<u8>>>,
}

impl Tunnel {
    pub fn open(target: &Target) -> Result<(UnixStream, Self), String> {
        let environment = login_shell::environment();
        let program = daemon_runtime::find_program("ssh", environment)
            .ok_or_else(|| "spawn ssh ENOENT".to_string())?;
        let mut command = Command::new(program);
        command
            .args(target.arguments())
            .env_clear()
            .envs(environment);
        Self::start(command).map_err(|error| error.to_string())
    }

    fn start(mut command: Command) -> std::io::Result<(UnixStream, Self)> {
        let (own, other) = UnixStream::pair()?;
        let output = other.try_clone()?;
        let mut child = command
            .stdin(Stdio::from(OwnedFd::from(other)))
            .stdout(Stdio::from(OwnedFd::from(output)))
            .stderr(Stdio::piped())
            .spawn()?;
        // The command holds copies of the other end. While they are open, the end of `ssh` would
        // not close the stream.
        drop(command);
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let shared = stderr.clone();
        let mut source = child.stderr.take().expect("stderr is piped");
        std::thread::spawn(move || {
            let mut chunk = [0; 4096];
            while let Ok(count @ 1..) = source.read(&mut chunk) {
                let mut text = shared.lock().unwrap();
                text.extend_from_slice(&chunk[..count]);
                let excess = text.len().saturating_sub(STDERR_LIMIT);
                text.drain(..excess);
            }
        });
        Ok((
            own,
            Self {
                child: Mutex::new(Some(child)),
                stderr,
            },
        ))
    }

    /// Why the connection failed. `ssh` closes its streams just before it ends, so this waits a
    /// moment for the reason.
    pub fn failure(&self) -> Option<String> {
        use std::os::unix::process::ExitStatusExt;
        let status = self
            .child
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|child| login_shell::wait(child, Duration::from_secs(1)));
        std::thread::sleep(Duration::from_millis(20));
        let stderr = String::from_utf8_lossy(&self.stderr.lock().unwrap())
            .trim()
            .to_string();
        if !stderr.is_empty() {
            return Some(stderr);
        }
        let status = status.filter(|status| !status.success())?;
        Some(match status.signal() {
            Some(signal) => format!("ssh exited with signal {signal}"),
            None => format!("ssh exited with code {}", status.code().unwrap_or_default()),
        })
    }

    pub fn close(&self) {
        if let Some(child) = self.child.lock().unwrap().take() {
            daemon_runtime::end(child, Duration::from_secs(2));
        }
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn builds_the_arguments_of_the_electron_shell() {
        let target = json!({ "host": " me@box ", "sshPort": 2222, "daemonPort": 7000 });
        let options = "-T -o BatchMode=yes -o ConnectTimeout=10 -o ClearAllForwardings=yes \
                       -o ExitOnForwardFailure=yes";
        assert_eq!(
            Target::parse(&target).unwrap().arguments().join(" "),
            format!("{options} -p 2222 -W 127.0.0.1:7000 me@box")
        );
        assert_eq!(
            Target::parse(&json!({ "host": "box" }))
                .unwrap()
                .arguments()
                .join(" "),
            format!("{options} -W 127.0.0.1:6767 box")
        );
    }

    #[test]
    fn refuses_what_could_be_an_option() {
        for (target, error) in [
            (json!({}), "SSH host is required"),
            (json!({ "host": "-oProxyCommand=x" }), "SSH host is invalid"),
            (json!({ "host": "a b" }), "SSH host is invalid"),
            (
                json!({ "host": "a", "sshPort": 0 }),
                "SSH port must be between 1 and 65535.",
            ),
            (
                json!({ "host": "a", "daemonPort": "1" }),
                "Daemon port must be between 1 and 65535.",
            ),
        ] {
            assert_eq!(Target::parse(&target), Err(error.into()));
        }
    }

    fn tunnel(script: &str) -> (UnixStream, Tunnel) {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        Tunnel::start(command).unwrap()
    }

    #[test]
    fn carries_bytes_and_ends_the_program_when_closed() {
        let (mut stream, tunnel) = tunnel("exec cat");
        let pid = tunnel.child.lock().unwrap().as_ref().unwrap().id() as libc::pid_t;
        stream.write_all(b"hello").unwrap();
        let mut answer = [0; 5];
        stream.read_exact(&mut answer).unwrap();
        assert_eq!(&answer, b"hello");
        tunnel.close();
        // The program is gone once the stream ends and its number no longer names a process.
        assert_eq!(stream.read(&mut answer).unwrap(), 0);
        while super::super::daemon_status::process_exists(pid) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_failure_quotes_the_program() {
        let (mut stream, failed) = tunnel("echo 'Permission denied (publickey).' >&2; exit 255");
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        assert_eq!(failed.failure().unwrap(), "Permission denied (publickey).");
        let (mut stream, silent) = tunnel("exit 255");
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        assert_eq!(silent.failure().unwrap(), "ssh exited with code 255");
    }
}
