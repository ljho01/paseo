//! The SOCKS5 ports through which the pages of remote hosts reach the network.
//!
//! JS answers the SOCKS requests and carries the bytes to the host and back. This
//! owns the sockets, on one thread for each window that has any. It lets in only
//! WebKit, which knows the password of the port, and gives loopback addresses
//! their real names.

use std::collections::{BTreeMap, HashMap};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rn_gpui_module::HostId;

use crate::http::Exchange;
use crate::loopback;

pub const USER: &str = "paseo";

/// How long a connection has to give the password.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
const READ_SIZE: usize = 64 * 1024;

const VERSION: u8 = 5;
const NO_LOGIN: u8 = 0;
const PASSWORD_LOGIN: u8 = 2;
const NO_ACCEPTABLE_LOGIN: u8 = 0xff;
const IPV4: u8 = 1;
const NAME: u8 = 3;
const IPV6: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Opened {
        port: u16,
        connection: u32,
        peer_port: u16,
    },
    Bytes {
        connection: u32,
        bytes: Vec<u8>,
    },
    /// The page has taken everything so far, which was `bytes` since the last time.
    Drained {
        connection: u32,
        bytes: usize,
    },
    /// The page sends no more.
    Ended {
        connection: u32,
    },
    Closed {
        connection: u32,
    },
}

enum Command {
    Listen(TcpListener, u16, String),
    Unlisten(u16),
    Write(u32, Vec<u8>),
    /// Whether to read from the page.
    Read(u32, bool),
    End(u32),
    Close(u32),
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

struct Proxy {
    commands: Sender<Command>,
    /// Wakes the thread out of its wait for the sockets.
    wake: UnixStream,
    passwords: Mutex<HashMap<u16, String>>,
}

/// The JS of a window, and its ports once it has asked for one.
struct Window {
    listener: Listener,
    proxy: Option<Arc<Proxy>>,
}

static WINDOWS: Mutex<BTreeMap<HostId, Window>> = Mutex::new(BTreeMap::new());

fn windows() -> MutexGuard<'static, BTreeMap<HostId, Window>> {
    WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends the events of the window's connections to `listener`. A reload of the
/// JS makes a new one, and the ports of the old one have nobody left to answer
/// them: they close, as they do when a window is forgotten.
pub fn connect(window: HostId, listener: impl Fn(Event) + Send + Sync + 'static) {
    let state = Window {
        listener: Arc::new(listener),
        proxy: None,
    };
    windows().insert(window, state);
}

pub fn forget(window: HostId) {
    windows().remove(&window);
}

fn proxy(window: HostId) -> Option<Arc<Proxy>> {
    windows().get(&window)?.proxy.clone()
}

/// Opens a port of this Mac that takes only connections with its password.
pub fn listen(window: HostId) -> Result<u16, String> {
    let proxy = {
        let mut windows = windows();
        let state = windows.get_mut(&window).ok_or("The window is closed")?;
        match &state.proxy {
            Some(proxy) => proxy.clone(),
            None => {
                let listener = state.listener.clone();
                let proxy = Proxy::start(move |event| listener(event))
                    .map_err(|error| error.to_string())?;
                state.proxy.insert(Arc::new(proxy)).clone()
            }
        }
    };
    proxy.listen().map_err(|error| error.to_string())
}

/// Closes a port with its connections.
pub fn close(window: HostId, port: u16) {
    if let Some(proxy) = proxy(window) {
        proxy.passwords().remove(&port);
        proxy.send(Command::Unlisten(port));
    }
}

/// The password of a port of any window.
pub fn password(port: u16) -> Option<String> {
    let windows = windows();
    let mut proxies = windows.values().filter_map(|window| window.proxy.as_ref());
    proxies.find_map(|proxy| proxy.passwords().get(&port).cloned())
}

pub fn write(window: HostId, connection: u32, bytes: Vec<u8>) {
    send(window, Command::Write(connection, bytes));
}

pub fn read(window: HostId, connection: u32, reads: bool) {
    send(window, Command::Read(connection, reads));
}

/// Sends no more to the page once it has what was written.
pub fn end(window: HostId, connection: u32) {
    send(window, Command::End(connection));
}

pub fn close_connection(window: HostId, connection: u32) {
    send(window, Command::Close(connection));
}

fn send(window: HostId, command: Command) {
    if let Some(proxy) = proxy(window) {
        proxy.send(command);
    }
}

fn new_password() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

impl Proxy {
    fn start(emit: impl Fn(Event) + Send + 'static) -> std::io::Result<Self> {
        let (commands, queue) = channel();
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        std::thread::Builder::new()
            .name("browser proxy".into())
            .spawn(move || {
                Sockets {
                    ports: HashMap::new(),
                    connections: HashMap::new(),
                    last: 0,
                    emit,
                }
                .run(&queue, &woken);
            })?;
        Ok(Proxy {
            commands,
            wake,
            passwords: Mutex::default(),
        })
    }

    fn passwords(&self) -> MutexGuard<'_, HashMap<u16, String>> {
        self.passwords
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn listen(&self) -> std::io::Result<u16> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let password = new_password()?;
        self.passwords().insert(port, password.clone());
        self.send(Command::Listen(listener, port, password));
        Ok(port)
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        // A full buffer means that the thread is about to wake anyway.
        let _ = (&self.wake).write(&[0]);
    }
}

enum Stage {
    Methods,
    Login,
    Request,
    Open,
}

/// What a client says before its connection is one to somewhere.
struct Greeting {
    stage: Stage,
    received: Vec<u8>,
}

enum Answer {
    /// Needs more bytes.
    None,
    Reply(Vec<u8>),
    /// The password is right. The bytes are for the client.
    LoggedIn(Vec<u8>),
    /// The bytes that ask JS for the connection.
    Request(Vec<u8>),
    /// The client gets the bytes and has to leave.
    Refuse(Vec<u8>),
}

impl Greeting {
    fn next(&mut self, password: &str) -> Answer {
        let bytes = &self.received;
        let (length, answer, stage) = match self.stage {
            Stage::Open => return Answer::None,
            Stage::Methods => {
                let [version, count, ..] = bytes[..] else {
                    return Answer::None;
                };
                let length = 2 + usize::from(count);
                let Some(methods) = bytes.get(2..length) else {
                    return Answer::None;
                };
                if version != VERSION || !methods.contains(&PASSWORD_LOGIN) {
                    return Answer::Refuse(vec![VERSION, NO_ACCEPTABLE_LOGIN]);
                }
                let answer = Answer::Reply(vec![VERSION, PASSWORD_LOGIN]);
                (length, answer, Stage::Login)
            }
            Stage::Login => {
                let text = |at: usize| {
                    let end = at + 1 + usize::from(*bytes.get(at)?);
                    Some((bytes.get(at + 1..end)?, end))
                };
                let Some((user, user_end)) = text(1) else {
                    return Answer::None;
                };
                let Some((given, length)) = text(user_end) else {
                    return Answer::None;
                };
                if user != USER.as_bytes() || !is_same(given, password.as_bytes()) {
                    return Answer::Refuse(vec![1, 1]);
                }
                (length, Answer::LoggedIn(vec![1, 0]), Stage::Request)
            }
            Stage::Request => {
                let Some((length, request)) = request(bytes) else {
                    return Answer::None;
                };
                (length, Answer::Request(request), Stage::Open)
            }
        };
        self.received.drain(..length);
        self.stage = stage;
        answer
    }
}

/// Compares without telling through the time it takes how much is right.
fn is_same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0, |differences, (left, right)| differences | (left ^ right))
            == 0
}

/// A SOCKS request with the real name of its host, and the length of the one it
/// was. JS refuses what is not one.
fn request(bytes: &[u8]) -> Option<(usize, Vec<u8>)> {
    let address_end = match *bytes.get(3)? {
        IPV4 => 8,
        IPV6 => 20,
        NAME => 5 + usize::from(*bytes.get(4)?),
        _ => return Some((bytes.len(), bytes.to_vec())),
    };
    let length = address_end + 2;
    let request = bytes.get(..length)?;
    let name = (request[3] == NAME)
        .then(|| std::str::from_utf8(&request[5..address_end]).ok())
        .flatten()
        .and_then(loopback::real_host);
    let Some(name) = name else {
        return Some((length, request.to_vec()));
    };
    let name = name.trim_start_matches('[').trim_end_matches(']');
    let mut real = request[..4].to_vec();
    real.push(name.len() as u8);
    real.extend_from_slice(name.as_bytes());
    real.extend_from_slice(&request[address_end..]);
    Some((length, real))
}

/// What JS answers before the connection is open: which login it takes, which
/// the client has behind it, and how the request went.
const METHOD_REPLY: usize = 2;
const REQUEST_REPLY: usize = 10;

struct Connection {
    stream: TcpStream,
    port: u16,
    password: String,
    greeting: Greeting,
    /// Until when the client has to log in. `None` once JS knows of it.
    deadline: Option<Instant>,
    replied: usize,
    exchange: Exchange,
    output: Vec<u8>,
    written: usize,
    /// How much of what JS wrote it has not heard about.
    unreported: usize,
    reads: bool,
    /// The page sends no more.
    ended: bool,
    /// JS writes no more.
    ends: bool,
    /// To be closed once the output is gone.
    leaves: bool,
}

impl Connection {
    fn has_output(&self) -> bool {
        self.written < self.output.len()
    }

    /// Writes what the client takes now, and returns whether it is still there.
    fn flush(&mut self) -> bool {
        while self.has_output() {
            match self.stream.write(&self.output[self.written..]) {
                Ok(0) => return false,
                Ok(count) => self.written += count,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
        self.output.clear();
        self.written = 0;
        if self.ends {
            let _ = self.stream.shutdown(Shutdown::Write);
        }
        !self.leaves && !(self.ends && self.ended)
    }

    /// Takes what JS writes: its two SOCKS replies, and then the server's bytes.
    fn write(&mut self, bytes: &[u8]) {
        self.unreported += bytes.len();
        let mut rest = bytes;
        while self.replied < METHOD_REPLY + REQUEST_REPLY && !rest.is_empty() {
            if self.replied >= METHOD_REPLY {
                self.output.push(rest[0]);
            }
            self.replied += 1;
            rest = &rest[1..];
        }
        if !rest.is_empty() {
            let bytes = self.exchange.response(rest);
            self.output.extend_from_slice(&bytes);
        }
    }
}

struct Sockets<E> {
    ports: HashMap<u16, (TcpListener, String)>,
    connections: HashMap<u32, Connection>,
    last: u32,
    emit: E,
}

impl<E: Fn(Event)> Sockets<E> {
    fn run(&mut self, commands: &Receiver<Command>, woken: &UnixStream) {
        let mut buffer = vec![0u8; READ_SIZE];
        loop {
            let ports: Vec<_> = self.ports.keys().copied().collect();
            let connections: Vec<_> = self.connections.keys().copied().collect();
            let mut waits = vec![wait(woken, libc::POLLIN)];
            waits.extend(
                ports
                    .iter()
                    .map(|port| wait(&self.ports[port].0, libc::POLLIN)),
            );
            waits.extend(connections.iter().map(|id| {
                let connection = &self.connections[id];
                let mut events = 0;
                if connection.reads && !connection.ended {
                    events |= libc::POLLIN;
                }
                if connection.has_output() {
                    events |= libc::POLLOUT;
                }
                let mut wait = wait(&connection.stream, events);
                // The system would report the end of the stream over and over.
                if connection.ended && events == 0 {
                    wait.fd = -1;
                }
                wait
            }));
            let deadline = self
                .connections
                .values()
                .filter_map(|connection| connection.deadline)
                .min();
            let timeout = deadline.map_or(-1, |deadline| {
                let left = deadline.saturating_duration_since(Instant::now());
                left.as_millis() as libc::c_int + 1
            });
            // SAFETY: the list is one of `pollfd`s with its length, and the
            // sockets in it stay open during the call.
            // It leaves out those with a negative number.
            let ready =
                unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as libc::nfds_t, timeout) };
            if ready < 0 && std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
                return;
            }

            while matches!((&*woken).read(&mut buffer), Ok(count) if count > 0) {}
            for (at, port) in ports.iter().enumerate() {
                if waits[1 + at].revents != 0 {
                    self.accept(*port);
                }
            }
            for (at, id) in connections.iter().enumerate() {
                let events = waits[1 + ports.len() + at].revents;
                if events & libc::POLLNVAL != 0 {
                    self.close(*id);
                    continue;
                }
                if events & libc::POLLOUT != 0 {
                    self.flush(*id);
                } else if events & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                    self.receive(*id, &mut buffer, events & libc::POLLIN == 0);
                }
            }
            let now = Instant::now();
            self.connections
                .retain(|_, connection| connection.deadline.is_none_or(|deadline| now < deadline));
            loop {
                match commands.try_recv() {
                    Ok(command) => self.obey(command),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
        }
    }

    fn accept(&mut self, port: u16) {
        let Some((listener, password)) = self.ports.get(&port) else {
            return;
        };
        while let Ok((stream, _)) = listener.accept() {
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let _ = stream.set_nodelay(true);
            // JS has 32 bits of a number to name a connection by.
            self.last = self.last.wrapping_add(1);
            self.connections.insert(
                self.last,
                Connection {
                    stream,
                    port,
                    password: password.clone(),
                    greeting: Greeting {
                        stage: Stage::Methods,
                        received: Vec::new(),
                    },
                    deadline: Some(Instant::now() + LOGIN_TIMEOUT),
                    replied: 0,
                    exchange: Exchange::new(),
                    output: Vec::new(),
                    written: 0,
                    unreported: 0,
                    reads: true,
                    ended: false,
                    ends: false,
                    leaves: false,
                },
            );
        }
    }

    fn receive(&mut self, id: u32, buffer: &mut [u8], is_gone: bool) {
        let Some(connection) = self.connections.get_mut(&id) else {
            return;
        };
        if is_gone && (connection.ended || !connection.reads) {
            return self.close(id);
        }
        match connection.stream.read(buffer) {
            Ok(0) => {
                connection.ended = true;
                if connection.deadline.is_some() {
                    return self.close(id);
                }
                let rest = connection.exchange.end_of_requests();
                self.pass_on(id, rest);
                (self.emit)(Event::Ended { connection: id });
                self.flush(id);
            }
            Ok(count) => self.take(id, &buffer[..count]),
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(_) => self.close(id),
        }
    }

    fn pass_on(&self, connection: u32, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            (self.emit)(Event::Bytes { connection, bytes });
        }
    }

    /// Takes bytes of the client.
    fn take(&mut self, id: u32, bytes: &[u8]) {
        let Some(connection) = self.connections.get_mut(&id) else {
            return;
        };
        if matches!(connection.greeting.stage, Stage::Open) {
            let bytes = connection.exchange.request(bytes);
            return self.pass_on(id, bytes);
        }
        connection.greeting.received.extend_from_slice(bytes);
        loop {
            match connection.greeting.next(&connection.password) {
                Answer::None => break,
                Answer::Reply(reply) => connection.output.extend(reply),
                Answer::Refuse(reply) => {
                    connection.output.extend(reply);
                    connection.leaves = true;
                    break;
                }
                Answer::LoggedIn(reply) => {
                    connection.output.extend(reply);
                    connection.deadline = None;
                    let peer = connection.stream.peer_addr();
                    (self.emit)(Event::Opened {
                        port: connection.port,
                        connection: id,
                        peer_port: peer.map_or(0, |address| address.port()),
                    });
                    (self.emit)(Event::Bytes {
                        connection: id,
                        bytes: vec![VERSION, 1, NO_LOGIN],
                    });
                }
                Answer::Request(request) => {
                    (self.emit)(Event::Bytes {
                        connection: id,
                        bytes: request,
                    });
                    let rest = std::mem::take(&mut connection.greeting.received);
                    if !rest.is_empty() {
                        let bytes = connection.exchange.request(&rest);
                        self.pass_on(id, bytes);
                    }
                    break;
                }
            }
        }
        self.flush(id);
    }

    fn flush(&mut self, id: u32) {
        let Some(connection) = self.connections.get_mut(&id) else {
            return;
        };
        if !connection.flush() {
            return self.close(id);
        }
        if !connection.has_output() && connection.unreported > 0 {
            let bytes = std::mem::take(&mut connection.unreported);
            (self.emit)(Event::Drained {
                connection: id,
                bytes,
            });
        }
    }

    fn close(&mut self, id: u32) {
        let connection = self.connections.remove(&id);
        if connection.is_some_and(|connection| connection.deadline.is_none()) {
            (self.emit)(Event::Closed { connection: id });
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Listen(listener, port, password) => {
                self.ports.insert(port, (listener, password));
            }
            Command::Unlisten(port) => {
                self.ports.remove(&port);
                let connections: Vec<_> = self
                    .connections
                    .iter()
                    .filter(|(_, connection)| connection.port == port)
                    .map(|(id, _)| *id)
                    .collect();
                for id in connections {
                    self.close(id);
                }
            }
            Command::Write(id, bytes) => {
                if let Some(connection) = self.connections.get_mut(&id) {
                    if !connection.ends {
                        connection.write(&bytes);
                        self.flush(id);
                    }
                }
            }
            Command::Read(id, reads) => {
                if let Some(connection) = self.connections.get_mut(&id) {
                    connection.reads = reads;
                }
            }
            Command::End(id) => {
                if let Some(connection) = self.connections.get_mut(&id) {
                    let rest = connection.exchange.end_of_responses();
                    connection.output.extend(rest);
                    connection.ends = true;
                    self.flush(id);
                }
            }
            Command::Close(id) => self.close(id),
        }
    }
}

fn wait(socket: &impl AsRawFd, events: libc::c_short) -> libc::pollfd {
    libc::pollfd {
        fd: socket.as_raw_fd(),
        events,
        revents: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Client {
        proxy: Proxy,
        events: Receiver<Event>,
        port: u16,
        stream: TcpStream,
    }

    impl Client {
        fn new() -> Self {
            let (sender, events) = channel();
            let proxy = Proxy::start(move |event| {
                let _ = sender.send(event);
            })
            .unwrap();
            let port = proxy.listen().unwrap();
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            Client {
                proxy,
                events,
                port,
                stream,
            }
        }

        fn event(&self) -> Event {
            self.events.recv_timeout(Duration::from_secs(5)).unwrap()
        }

        fn bytes(&self) -> Vec<u8> {
            match self.event() {
                Event::Bytes { bytes, .. } => bytes,
                event => panic!("{event:?} instead of bytes"),
            }
        }

        fn read(&mut self, count: usize) -> Vec<u8> {
            let mut bytes = vec![0; count];
            self.stream.read_exact(&mut bytes).unwrap();
            bytes
        }

        fn log_in(&mut self, password: &str) {
            self.stream.write_all(&[5, 2, 0, 2]).unwrap();
            assert_eq!(self.read(2), [5, 2]);
            let mut login = vec![1, 5];
            login.extend(b"paseo");
            login.push(password.len() as u8);
            login.extend(password.as_bytes());
            self.stream.write_all(&login).unwrap();
        }

        /// Opens a connection to `host`, port 80, and returns its number.
        fn open(&mut self, host: &str, host_for_js: &str) -> u32 {
            let password = self.proxy.passwords()[&self.port].clone();
            self.log_in(&password);
            assert_eq!(self.read(2), [1, 0]);
            let Event::Opened { connection, .. } = self.event() else {
                panic!("no connection");
            };
            assert_eq!(self.bytes(), [5, 1, 0]);
            self.proxy.send(Command::Write(connection, vec![5, 0]));
            assert_eq!(
                self.event(),
                Event::Drained {
                    connection,
                    bytes: 2
                }
            );
            let request = |host: &str| {
                let mut request = vec![5, 1, 0, 3, host.len() as u8];
                request.extend(host.as_bytes());
                request.extend([0, 80]);
                request
            };
            // A client may send its request in pieces.
            let (start, end) = (&request(host)[..7], &request(host)[7..]);
            self.stream.write_all(start).unwrap();
            std::thread::sleep(Duration::from_millis(20));
            self.stream.write_all(end).unwrap();
            assert_eq!(self.bytes(), request(host_for_js));
            let reply = vec![5, 0, 0, 1, 0, 0, 0, 0, 0, 0];
            self.proxy.send(Command::Write(connection, reply.clone()));
            assert_eq!(self.read(10), reply);
            assert_eq!(
                self.event(),
                Event::Drained {
                    connection,
                    bytes: 10
                }
            );
            connection
        }
    }

    #[test]
    fn a_connection_carries_bytes_with_the_real_names() {
        let mut client = Client::new();
        let connection = client.open("paseo-loopback.localhost", "localhost");
        client
            .stream
            .write_all(b"GET / HTTP/1.1\r\nHost: paseo-loopback.localhost\r\n\r\n")
            .unwrap();
        assert_eq!(client.bytes(), b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        let answer = b"HTTP/1.1 302 Found\r\nLocation: http://localhost/\r\n\r\n".to_vec();
        let bytes = answer.len();
        client.proxy.send(Command::Write(connection, answer));
        assert_eq!(client.event(), Event::Drained { connection, bytes });
        client.proxy.send(Command::End(connection));
        let mut received = String::new();
        client.stream.read_to_string(&mut received).unwrap();
        assert_eq!(
            received,
            "HTTP/1.1 302 Found\r\nLocation: http://paseo-loopback.localhost/\r\n\r\n"
        );
        client.stream.shutdown(Shutdown::Write).unwrap();
        assert_eq!(client.event(), Event::Ended { connection });
        assert_eq!(client.event(), Event::Closed { connection });
    }

    #[test]
    fn a_paused_connection_holds_its_bytes_back() {
        let mut client = Client::new();
        let connection = client.open("example.com", "example.com");
        client.proxy.send(Command::Read(connection, false));
        std::thread::sleep(Duration::from_millis(50));
        client.stream.write_all(b"\x16tls").unwrap();
        assert!(client
            .events
            .recv_timeout(Duration::from_millis(100))
            .is_err());
        client.proxy.send(Command::Read(connection, true));
        assert_eq!(client.bytes(), b"\x16tls");
        client.proxy.send(Command::Unlisten(client.port));
        assert_eq!(client.event(), Event::Closed { connection });
        assert_eq!(client.stream.read(&mut [0; 1]).unwrap_or(0), 0);
    }

    #[test]
    fn nobody_gets_in_without_the_password() {
        let mut client = Client::new();
        client.stream.write_all(&[5, 1, 0]).unwrap();
        assert_eq!(client.read(2), [5, 0xff]);
        assert_eq!(client.stream.read(&mut [0; 1]).unwrap_or(0), 0);

        let mut client = Client::new();
        client.log_in("wrong");
        assert_eq!(client.read(2), [1, 1]);
        assert_eq!(client.stream.read(&mut [0; 1]).unwrap_or(0), 0);
        assert!(client
            .events
            .recv_timeout(Duration::from_millis(100))
            .is_err());
    }

    #[test]
    fn a_window_that_closes_takes_only_its_own_ports_along() {
        let other = HostId::from_index(1).expect("the host after the first");
        connect(HostId::FIRST, |_| {});
        connect(other, |_| {});
        let kept = listen(HostId::FIRST).unwrap();
        let port = listen(other).unwrap();
        assert!(password(port).is_some());

        forget(other);

        assert_eq!(password(port), None);
        assert!(listen(other).is_err());
        assert!(password(kept).is_some());
        let is_open = |port| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok();
        let end = Instant::now() + Duration::from_secs(5);
        while is_open(port) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!is_open(port));
        assert!(is_open(kept));
        forget(HostId::FIRST);
    }

    #[test]
    fn requests_for_addresses_are_whole() {
        assert_eq!(request(&[5, 1, 0, 1, 10, 0, 0, 1, 0]), None);
        let v4 = [5, 1, 0, 1, 10, 0, 0, 1, 0, 80];
        assert_eq!(request(&v4), Some((10, v4.to_vec())));
        let mut v6 = vec![5, 1, 0, 3, 27];
        v6.extend(b"paseo-loopback-v6.localhost");
        v6.extend([1, 2, 9]);
        assert_eq!(
            request(&v6),
            Some((34, vec![5, 1, 0, 3, 3, b':', b':', b'1', 1, 2]))
        );
    }
}
