//! WebSocket connections that a socket address cannot name: over the private socket of the
//! daemon on this computer, and through `ssh` to another one.
//!
//! Sessions, limits and messages are the ones of `local-transport.ts` in the Electron shell.

use super::commands::{caller, Commands};
use super::ssh;
use rn_gpui_module::HostId;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tungstenite::error::ProtocolError;
use tungstenite::handshake::client::ClientHandshake;
use tungstenite::handshake::HandshakeError;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};

pub const COMMANDS: Commands = &[
    ("open_local_daemon_transport", |args| {
        let window = caller();
        open(args, SETUP_TIMEOUT, move |session, event| {
            emit_to(window, session, event);
        })
        .map(|()| Value::Null)
    }),
    ("close_local_daemon_transport", |args| {
        close(args["sessionId"].as_str().unwrap_or_default());
        Ok(Value::Null)
    }),
];

const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the daemon gets to answer that the connection closes.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// The largest message the `ws` package accepts.
const LARGEST_MESSAGE: usize = 100 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Event {
    Open,
    Text(String),
    Binary(Vec<u8>),
    Close { code: u16, reason: String },
    Error(String),
}

type Listener = Box<dyn Fn(&str, Event) + Send + Sync>;

static LISTENERS: Mutex<BTreeMap<HostId, Arc<Listener>>> = Mutex::new(BTreeMap::new());

/// Sends the events of the sessions that `window` opens to `listener`. A window calls this again
/// when its JavaScript starts over, and the connections of the old one have nobody left to talk to.
pub fn listen(window: HostId, listener: impl Fn(&str, Event) + Send + Sync + 'static) {
    forget(window);
    let mut listeners = LISTENERS.lock().unwrap();
    listeners.insert(window, Arc::new(Box::new(listener)));
}

/// Ends the connections of a window that is gone.
pub fn forget(window: HostId) {
    LISTENERS.lock().unwrap().remove(&window);
    close_where(|session| session.window == window);
}

fn emit_to(window: HostId, session: &str, event: Event) {
    let listener = LISTENERS.lock().unwrap().get(&window).cloned();
    if let Some(listener) = listener {
        listener(session, event);
    }
}

enum Outgoing {
    Message(Message),
    Close,
}

struct Session {
    window: HostId,
    outgoing: Sender<Outgoing>,
    /// Wakes the thread of the session out of its wait for the daemon.
    wake: UnixStream,
    link: Mutex<Link>,
}

#[derive(Default)]
struct Link {
    open: bool,
    closed: bool,
    stream: Option<UnixStream>,
    tunnel: Option<Arc<ssh::Tunnel>>,
}

fn sessions() -> MutexGuard<'static, HashMap<String, Arc<Session>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Arc<Session>>>> = OnceLock::new();
    SESSIONS.get_or_init(Mutex::default).lock().unwrap()
}

enum Target {
    Socket(String),
    Ssh(ssh::Target),
}

impl Target {
    fn parse(value: &Value) -> Result<Self, String> {
        if !value.is_object() {
            return Err("Desktop transport target must be an object.".into());
        }
        match value["transportType"].as_str() {
            Some("socket" | "pipe") => match value["transportPath"].as_str().map(str::trim) {
                Some(path) if !path.is_empty() => Ok(Self::Socket(path.into())),
                _ => Err("Local transport path is required.".into()),
            },
            Some("ssh") => ssh::Target::parse(value).map(Self::Ssh),
            _ => Err("Unsupported desktop transport type.".into()),
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Socket(_) => "local daemon socket".into(),
            Self::Ssh(target) => format!("Remote SSH host {}", target.host),
        }
    }
}

fn open(
    input: &Value,
    timeout: Duration,
    emit: impl Fn(&str, Event) + Send + 'static,
) -> Result<(), String> {
    let id = input["sessionId"].as_str().unwrap_or_default().trim();
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
    if id.is_empty() || id.len() > 128 || !id.bytes().all(allowed) {
        return Err("Desktop transport session ID is invalid.".into());
    }
    let target = Target::parse(&input["target"])?;
    let (outgoing, queue) = channel();
    let (wake, woken) = UnixStream::pair().map_err(|error| error.to_string())?;
    for end in [&wake, &woken] {
        end.set_nonblocking(true)
            .map_err(|error| error.to_string())?;
    }
    let session = Arc::new(Session {
        window: caller(),
        outgoing,
        wake,
        link: Mutex::default(),
    });
    {
        let mut sessions = sessions();
        if sessions.contains_key(id) {
            return Err(format!("Local transport session already exists: {id}"));
        }
        sessions.insert(id.into(), session.clone());
    }
    let id = id.to_string();
    std::thread::Builder::new()
        .name("daemon transport".into())
        .spawn(move || {
            let last = session.run(
                &id,
                &target,
                &queue,
                &woken,
                Instant::now() + timeout,
                &emit,
            );
            if session.finish(&id) {
                emit(&id, last);
            }
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Queues a message. Messages leave in the order of the calls.
pub fn send(id: &str, message: Payload) -> Result<(), String> {
    let session = sessions()
        .get(id)
        .cloned()
        .ok_or_else(|| format!("Local transport session not found: {id}"))?;
    if !session.link.lock().unwrap().open {
        return Err("Local transport session is not open yet.".into());
    }
    let message = match message {
        Payload::Text(text) => Message::text(text),
        Payload::Binary(bytes) => Message::binary(bytes),
    };
    session
        .outgoing
        .send(Outgoing::Message(message))
        .map_err(|_| "Local transport session is closed.".to_string())?;
    session.wake();
    Ok(())
}

pub enum Payload {
    Text(String),
    Binary(Vec<u8>),
}

fn close(id: &str) {
    let session = sessions().remove(id);
    if let Some(session) = session {
        session.close();
    }
}

/// Ends every connection, with the `ssh` programs behind them.
pub fn close_all() {
    close_where(|_| true);
}

fn close_where(ends: impl Fn(&Session) -> bool) {
    let closed: Vec<_> = sessions()
        .extract_if(|_, session| ends(session))
        .map(|(_, session)| session)
        .collect();
    for session in closed {
        session.close();
    }
}

impl Session {
    fn wake(&self) {
        // A full buffer means that the thread is about to wake anyway.
        let _ = (&self.wake).write(&[0]);
    }

    /// The app is done with this session. No event follows.
    fn close(&self) {
        let mut link = self.link.lock().unwrap();
        link.closed = true;
        if let Some(tunnel) = &link.tunnel {
            tunnel.close();
        }
        if link.open {
            let _ = self.outgoing.send(Outgoing::Close);
            self.wake();
        } else if let Some(stream) = &link.stream {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Lets go of the connection. Answers whether the app still waits for its end.
    fn finish(&self, id: &str) -> bool {
        let mut link = self.link.lock().unwrap();
        let expected = !link.closed;
        link.closed = true;
        link.open = false;
        if let Some(tunnel) = link.tunnel.take() {
            tunnel.close();
        }
        link.stream = None;
        drop(link);
        if expected {
            sessions().remove(id);
        }
        expected
    }

    /// Runs the connection to its end and answers with the last event.
    fn run(
        &self,
        id: &str,
        target: &Target,
        queue: &Receiver<Outgoing>,
        woken: &UnixStream,
        deadline: Instant,
        emit: &impl Fn(&str, Event),
    ) -> Event {
        let mut socket = match self.connect(target, deadline) {
            Ok(socket) => socket,
            Err(Failure::TimedOut) => {
                return Event::Error(format!(
                    "Connection to {} timed out during setup.",
                    target.describe()
                ))
            }
            Err(Failure::Refused(reason)) => {
                let tunnel = self.link.lock().unwrap().tunnel.clone();
                let detail = tunnel
                    .and_then(|tunnel| tunnel.failure())
                    .map_or(String::new(), |detail| format!(": {detail}"));
                return Event::Error(format!(
                    "Failed to connect to {}: {reason}{detail}",
                    target.describe()
                ));
            }
        };
        {
            let mut link = self.link.lock().unwrap();
            if link.closed {
                return ended();
            }
            link.open = true;
        }
        emit(id, Event::Open);
        exchange(&mut socket, queue, woken, |event| {
            if !self.link.lock().unwrap().closed {
                emit(id, event);
            }
        })
    }

    fn connect(
        &self,
        target: &Target,
        deadline: Instant,
    ) -> Result<WebSocket<UnixStream>, Failure> {
        let stream = match target {
            Target::Socket(path) => UnixStream::connect(path)
                .map_err(|error| Failure::Refused(connect_error(&error, path)))?,
            Target::Ssh(target) => {
                let (stream, tunnel) = ssh::Tunnel::open(target).map_err(Failure::Refused)?;
                self.link.lock().unwrap().tunnel = Some(Arc::new(tunnel));
                stream
            }
        };
        {
            let mut link = self.link.lock().unwrap();
            if link.closed {
                return Err(Failure::Refused("closed".into()));
            }
            link.stream = stream.try_clone().ok();
        }
        handshake(stream, deadline)
    }
}

enum Failure {
    TimedOut,
    Refused(String),
}

fn handshake(stream: UnixStream, deadline: Instant) -> Result<WebSocket<UnixStream>, Failure> {
    let refused = |error: std::io::Error| Failure::Refused(error.to_string());
    let config = WebSocketConfig::default()
        .max_message_size(Some(LARGEST_MESSAGE))
        .max_frame_size(Some(LARGEST_MESSAGE));
    // The handshake waits in short steps, so that it can give up at the deadline.
    stream
        .set_read_timeout(Some(Duration::from_millis(250)))
        .map_err(refused)?;
    let request = tungstenite::client::IntoClientRequest::into_client_request("ws://localhost/ws")
        .map_err(|error| Failure::Refused(error.to_string()))?;
    let mut step = ClientHandshake::start(stream, request, Some(config))
        .map_err(|error| Failure::Refused(error.to_string()))?
        .handshake();
    loop {
        match step {
            Ok((socket, _)) => return Ok(socket),
            Err(HandshakeError::Interrupted(_)) if Instant::now() > deadline => {
                return Err(Failure::TimedOut)
            }
            Err(HandshakeError::Interrupted(waiting)) => step = waiting.handshake(),
            Err(HandshakeError::Failure(error)) => {
                return Err(Failure::Refused(handshake_error(&error)))
            }
        }
    }
}

fn handshake_error(error: &Error) -> String {
    match error {
        Error::Http(answer) => {
            format!("Unexpected server response: {}", answer.status().as_u16())
        }
        Error::Io(_) | Error::ConnectionClosed | Error::Protocol(_) => "socket hang up".into(),
        error => error.to_string(),
    }
}

/// Names the failure the way Node does, which the app and its users know.
fn connect_error(error: &std::io::Error, path: &str) -> String {
    let code = match error.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::ConnectionRefused => "ECONNREFUSED",
        ErrorKind::PermissionDenied => "EACCES",
        _ => return error.to_string(),
    };
    format!("connect {code} {path}")
}

/// A connection that broke off without saying why.
fn ended() -> Event {
    Event::Close {
        code: 1006,
        reason: String::new(),
    }
}

/// Moves messages both ways until the connection ends.
fn exchange(
    socket: &mut WebSocket<UnixStream>,
    queue: &Receiver<Outgoing>,
    woken: &UnixStream,
    emit: impl Fn(Event),
) -> Event {
    if socket.get_ref().set_nonblocking(true).is_err() {
        return ended();
    }
    let mut goodbye: Option<Event> = None;
    let mut closing: Option<Instant> = None;
    loop {
        loop {
            match socket.read() {
                Ok(Message::Text(text)) => emit(Event::Text(text.as_str().to_string())),
                Ok(Message::Binary(bytes)) => emit(Event::Binary(bytes.into())),
                Ok(Message::Close(frame)) => {
                    closing.get_or_insert_with(Instant::now);
                    goodbye = Some(frame.map_or(
                        Event::Close {
                            code: 1005,
                            reason: String::new(),
                        },
                        |frame| Event::Close {
                            code: frame.code.into(),
                            reason: frame.reason.as_str().to_string(),
                        },
                    ));
                }
                Ok(_) => {}
                Err(Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => break,
                Err(
                    Error::Io(_)
                    | Error::ConnectionClosed
                    | Error::AlreadyClosed
                    | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
                ) => return goodbye.unwrap_or_else(ended),
                Err(error) => {
                    if goodbye.is_none() {
                        emit(Event::Error(error.to_string()));
                    }
                    return goodbye.unwrap_or_else(ended);
                }
            }
        }
        loop {
            let result = match queue.try_recv() {
                Ok(Outgoing::Message(message)) => socket.write(message),
                Ok(Outgoing::Close) => {
                    closing.get_or_insert_with(Instant::now);
                    socket.close(None)
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            };
            if !can_go_on(&result) {
                return goodbye.unwrap_or_else(ended);
            }
        }
        let flushed = socket.flush();
        if !can_go_on(&flushed) {
            return goodbye.unwrap_or_else(ended);
        }
        if closing.is_some_and(|since| since.elapsed() > CLOSE_TIMEOUT) {
            return goodbye.unwrap_or_else(ended);
        }
        wait(socket.get_ref(), flushed.is_err(), woken, closing.is_some());
    }
}

/// A message that did not fit into the socket stays in the buffer of the WebSocket.
fn can_go_on(result: &Result<(), Error>) -> bool {
    match result {
        Ok(()) => true,
        Err(Error::Io(error)) => error.kind() == ErrorKind::WouldBlock,
        // The end of a connection is read, with what the other side said last.
        Err(Error::ConnectionClosed | Error::AlreadyClosed | Error::Protocol(_)) => true,
        Err(_) => false,
    }
}

/// Sleeps until the daemon sent something, can take more, or a message is queued.
fn wait(stream: &UnixStream, writes: bool, woken: &UnixStream, closing: bool) {
    let mut events = libc::POLLIN;
    if writes {
        events |= libc::POLLOUT;
    }
    let mut waits = [
        libc::pollfd {
            fd: stream.as_raw_fd(),
            events,
            revents: 0,
        },
        libc::pollfd {
            fd: woken.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    let timeout = if closing { 100 } else { -1 };
    // SAFETY: both descriptors are open while their streams are borrowed.
    unsafe { libc::poll(waits.as_mut_ptr(), 2, timeout) };
    let mut woken = woken;
    let mut bytes = [0; 256];
    while matches!(woken.read(&mut bytes), Ok(1..)) {}
}

#[cfg(test)]
mod tests;
