//! nilk-http against a local HTTP server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use nilk_http::ErrorKind;
use serde::{Deserialize, Serialize};

/// Runs `future` in a task of a test app and returns its output.
fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = nilk_test::TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            nilk::use_hook(move || nilk::spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        nilk::Text::new("x").into()
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

/// A request as the server saw it.
#[derive(Debug, Default)]
struct Seen {
    line: String,
    headers: Vec<String>,
    body: Vec<u8>,
}

/// Serves one connection with `respond`, on a thread. Returns the URL
/// and what the server received.
fn serve(
    respond: impl FnOnce(&Seen) -> String + Send + 'static,
) -> (String, std::thread::JoinHandle<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut seen = Seen::default();
        reader.read_line(&mut seen.line).unwrap();
        let mut len = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim_end().to_string();
            if line.is_empty() {
                break;
            }
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                len = v.parse().unwrap();
            }
            seen.headers.push(line);
        }
        seen.body = vec![0; len];
        reader.read_exact(&mut seen.body).unwrap();
        let reply = respond(&seen);
        (&stream).write_all(reply.as_bytes()).unwrap();
        seen
    });
    (url, handle)
}

fn reply(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nX-Test: yes\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Note {
    id: u32,
    title: String,
}

#[test]
fn gets_json() {
    let (url, server) =
        serve(|_| reply("200 OK", "application/json", r#"[{"id":1,"title":"Milk"}]"#));
    let resp = run(nilk_http::get(&format!("{url}/notes"))
        .header("Authorization", "Bearer t")
        .send())
    .unwrap();
    assert!(resp.ok());
    assert_eq!(resp.header("x-test"), Some("yes"));
    assert_eq!(
        resp.json::<Vec<Note>>().unwrap(),
        [Note {
            id: 1,
            title: "Milk".into()
        }]
    );
    let seen = server.join().unwrap();
    assert_eq!(seen.line.trim_end(), "GET /notes HTTP/1.1");
    assert!(
        seen.headers
            .iter()
            .any(|h| h.eq_ignore_ascii_case("authorization: Bearer t")),
        "{:?}",
        seen.headers
    );
    assert!(
        seen.headers
            .iter()
            .any(|h| h.to_ascii_lowercase().starts_with("user-agent: nilk-http/"))
    );
}

#[test]
fn posts_json() {
    let (url, server) = serve(|seen| {
        reply(
            "201 Created",
            "text/plain",
            &String::from_utf8_lossy(&seen.body),
        )
    });
    let note = Note {
        id: 2,
        title: "Eggs".into(),
    };
    let resp = run(nilk_http::post(&url).json(&note).send()).unwrap();
    assert_eq!(resp.status, 201);
    assert_eq!(resp.text().unwrap(), r#"{"id":2,"title":"Eggs"}"#);
    let seen = server.join().unwrap();
    assert!(seen.line.starts_with("POST / "));
    assert!(
        seen.headers
            .iter()
            .any(|h| h.eq_ignore_ascii_case("content-type: application/json"))
    );
}

#[test]
fn error_statuses_and_bad_bodies() {
    let (url, _server) = serve(|_| reply("404 Not Found", "text/plain", "no such note"));
    let resp = run(nilk_http::get(&url).send()).unwrap();
    assert!(!resp.ok());
    assert!(
        resp.json::<Note>()
            .is_err_and(|e| e.kind == ErrorKind::Body)
    );
    let err = resp.error_for_status().unwrap_err();
    assert_eq!((err.kind, err.status), (ErrorKind::Status, Some(404)));
    assert!(err.message.contains("no such note"), "{err}");
}

#[test]
fn invalid_urls_and_refused_connections() {
    let err = run(nilk_http::get("not a url").send()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidUrl);
    // A port nothing listens on.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let err = run(nilk_http::get(&format!("http://127.0.0.1:{port}/")).send()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Network, "{err}");
}

#[test]
fn times_out() {
    let (url, _server) = serve(|_| {
        std::thread::sleep(Duration::from_millis(500));
        reply("200 OK", "text/plain", "late")
    });
    let err = run(nilk_http::get(&url)
        .timeout(Duration::from_millis(100))
        .send())
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Timeout, "{err}");
}
