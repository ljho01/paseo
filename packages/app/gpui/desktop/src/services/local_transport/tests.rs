use super::*;
use serde_json::json;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use tungstenite::protocol::CloseFrame;

static EVENTS: Mutex<Vec<(String, Event)>> = Mutex::new(Vec::new());

fn record(session: &str, event: Event) {
    EVENTS.lock().unwrap().push((session.into(), event));
}

/// The next event of a session, which the test waits for.
fn next(session: &str) -> Event {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let mut events = EVENTS.lock().unwrap();
        if let Some(index) = events.iter().position(|(id, _)| id == session) {
            return events.remove(index).1;
        }
        drop(events);
        assert!(Instant::now() < deadline, "no event for {session}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn input(session: &str, path: &std::path::Path) -> Value {
    json!({
        "sessionId": session,
        "target": { "transportType": "socket", "transportPath": path },
    })
}

/// A daemon that serves one connection.
fn daemon(
    serve: impl FnOnce(UnixStream) + Send + 'static,
) -> (tempfile::TempDir, PathBuf, std::thread::JoinHandle<()>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("owner.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let thread = std::thread::spawn(move || serve(listener.accept().unwrap().0));
    (folder, path, thread)
}

const LIMIT: Duration = Duration::from_secs(10);

#[test]
fn carries_messages_both_ways_in_order() {
    let (_folder, path, daemon) = daemon(|stream| {
        let limits = WebSocketConfig::default().max_frame_size(None);
        let mut socket = tungstenite::accept_with_config(stream, Some(limits)).unwrap();
        for _ in 0..502 {
            let message = socket.read().unwrap();
            socket.send(message).unwrap();
        }
        socket
            .close(Some(CloseFrame {
                code: 4401.into(),
                reason: "bye".into(),
            }))
            .unwrap();
        while socket.read().is_ok() {}
    });
    open(&input("order", &path), LIMIT, record).unwrap();
    assert_eq!(next("order"), Event::Open);
    for index in 0..500 {
        send("order", Payload::Text(format!("message {index} 한국어"))).unwrap();
    }
    let large: Vec<u8> = (0..20 * 1024 * 1024).map(|index| index as u8).collect();
    send("order", Payload::Binary(large.clone())).unwrap();
    send("order", Payload::Text("last".into())).unwrap();
    for index in 0..500 {
        assert_eq!(
            next("order"),
            Event::Text(format!("message {index} 한국어"))
        );
    }
    assert!(next("order") == Event::Binary(large));
    assert_eq!(next("order"), Event::Text("last".into()));
    let closed = Event::Close {
        code: 4401,
        reason: "bye".into(),
    };
    assert_eq!(next("order"), closed);
    daemon.join().unwrap();
    let gone = send("order", Payload::Text("late".into())).unwrap_err();
    assert_eq!(gone, "Local transport session not found: order");
}

#[test]
fn a_daemon_that_goes_away_closes_the_session() {
    let (_folder, path, daemon) = daemon(|stream| {
        drop(tungstenite::accept(stream).unwrap());
    });
    open(&input("gone", &path), LIMIT, record).unwrap();
    assert_eq!(next("gone"), Event::Open);
    assert_eq!(next("gone"), ended());
    daemon.join().unwrap();
}

#[test]
fn the_app_closes_without_an_event() {
    let (_folder, path, daemon) = daemon(|stream| {
        let mut socket = tungstenite::accept(stream).unwrap();
        assert_eq!(socket.read().unwrap(), Message::text("before"));
        assert!(matches!(socket.read().unwrap(), Message::Close(None)));
        assert!(socket.read().is_err());
    });
    open(&input("closes", &path), LIMIT, record).unwrap();
    assert_eq!(next("closes"), Event::Open);
    send("closes", Payload::Text("before".into())).unwrap();
    close("closes");
    daemon.join().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let events = EVENTS.lock().unwrap();
    assert!(!events.iter().any(|(id, _)| id == "closes"));
}

#[test]
fn says_why_a_connection_failed() {
    let missing = std::path::Path::new("/nowhere/owner.sock");
    open(&input("missing", missing), LIMIT, record).unwrap();
    assert_eq!(
        next("missing"),
        Event::Error(
            "Failed to connect to local daemon socket: connect ENOENT /nowhere/owner.sock".into()
        )
    );

    let (_folder, path, refusing) = daemon(|mut stream| {
        let _ = stream.read(&mut [0; 1024]);
        let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n");
    });
    open(&input("refused", &path), LIMIT, record).unwrap();
    assert_eq!(
        next("refused"),
        Event::Error(
            "Failed to connect to local daemon socket: Unexpected server response: 401".into()
        )
    );
    refusing.join().unwrap();

    let (_folder, path, silent) = daemon(
        |mut stream| {
            while matches!(stream.read(&mut [0; 1024]), Ok(1..)) {}
        },
    );
    open(&input("silent", &path), Duration::from_millis(100), record).unwrap();
    assert_eq!(
        next("silent"),
        Event::Error("Connection to local daemon socket timed out during setup.".into())
    );
    silent.join().unwrap();
}

#[test]
fn refuses_what_is_not_a_session() {
    let (_folder, path, daemon) = daemon(
        |mut stream| {
            while matches!(stream.read(&mut [0; 1024]), Ok(1..)) {}
        },
    );
    let input = input("setup", &path);
    open(&input, LIMIT, record).unwrap();
    assert_eq!(
        open(&input, LIMIT, record),
        Err("Local transport session already exists: setup".into())
    );
    assert_eq!(
        send("setup", Payload::Text("early".into())),
        Err("Local transport session is not open yet.".into())
    );
    close("setup");
    daemon.join().unwrap();

    for (input, error) in [
        (
            json!({ "sessionId": "a b" }),
            "Desktop transport session ID is invalid.",
        ),
        (
            json!({ "sessionId": "a" }),
            "Desktop transport target must be an object.",
        ),
        (
            json!({ "sessionId": "a", "target": { "transportType": "socket" } }),
            "Local transport path is required.",
        ),
        (
            json!({ "sessionId": "a", "target": { "transportType": "tcp" } }),
            "Unsupported desktop transport type.",
        ),
    ] {
        assert_eq!(open(&input, LIMIT, record), Err(error.into()));
    }
}
