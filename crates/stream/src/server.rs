use crate::{
    Design, Library, Scene,
    library::is_id,
    live::{Live, now_ms},
};
use anyhow::{Context, Result};
use base64::{Engine, prelude::BASE64_STANDARD};
use sha1::{Digest, Sha1};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

/// The port of the address that's put into the streaming software.
pub const PORT: u16 = 16222;
/// More than any streaming software opens at once.
const MOST_CONNECTIONS: usize = 128;
const LONGEST_HEAD: usize = 16 << 10;

/// The page for streaming software. It's gone when this is dropped.
pub struct Stream {
    live: Arc<Live>,
    at: Vec<SocketAddr>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Stream {
    /// Only programs on this computer can reach it. Port 0 takes any that's
    /// free.
    pub fn start(library: Library, port: u16) -> Result<Self> {
        let main = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .with_context(|| format!("the port {port} for the overlay is taken"))?;
        let port = main.local_addr()?.port();
        // Browsers try this one first for the names the designs have.
        let other = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).ok();
        let live = Arc::new(Live::new(library, port));
        let open = Arc::new(AtomicUsize::new(0));
        let mut stream = Self {
            live: live.clone(),
            at: Vec::new(),
            threads: Vec::new(),
        };
        for listener in std::iter::once(main).chain(other) {
            stream.at.push(listener.local_addr()?);
            let (live, open) = (live.clone(), open.clone());
            let thread = thread::Builder::new()
                .name("overlay".into())
                .spawn(move || listen(&listener, &live, &open))?;
            stream.threads.push(thread);
        }
        Ok(stream)
    }

    pub fn port(&self) -> u16 {
        self.at[0].port()
    }

    /// What to put into the streaming software. It never changes.
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port())
    }

    /// A page that always shows this design, for looking at it.
    pub fn preview(&self, design: &str) -> String {
        format!("{}?design={design}", self.address())
    }

    pub fn library(&self) -> &Library {
        &self.live.library
    }

    /// Every open page shows this right away.
    pub fn show(&self, scene: Scene) {
        self.live.show(scene);
    }

    pub fn choose(&self, design: &str) {
        self.live.choose(design);
    }

    /// Has to be called when a design has been changed.
    pub fn refresh(&self) {
        self.live.refresh();
    }

    /// How many pages are open.
    pub fn connected(&self) -> usize {
        self.live.connected()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.live.stop();
        for at in &self.at {
            // Wakes the listener up.
            let _ = TcpStream::connect_timeout(at, Duration::from_secs(1));
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn listen(listener: &TcpListener, live: &Arc<Live>, open: &Arc<AtomicUsize>) {
    for stream in listener.incoming() {
        if live.is_over() {
            return;
        }
        let Ok(stream) = stream else {
            // Out of handles, for example.
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if open.fetch_add(1, Ordering::AcqRel) >= MOST_CONNECTIONS {
            open.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let (live, opened) = (live.clone(), open.clone());
        let started = thread::Builder::new()
            .name("overlay page".into())
            .spawn(move || {
                // A page that's gone is no error of ours.
                let _ = answer(stream, &live);
                opened.fetch_sub(1, Ordering::AcqRel);
            });
        if started.is_err() {
            open.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

#[derive(Default)]
struct Request {
    path: String,
    query: String,
    host: String,
    origin: Option<String>,
    key: Option<String>,
}

fn read(stream: &mut TcpStream) -> std::io::Result<Option<Request>> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut head = Vec::new();
    let mut part = [0; 2048];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut part)?;
        if read == 0 || head.len() + read > LONGEST_HEAD {
            return Ok(None);
        }
        head.extend(&part[..read]);
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    if parsed.parse(&head).is_err() || parsed.method != Some("GET") {
        return Ok(None);
    }
    let (path, query) = parsed
        .path
        .unwrap_or("/")
        .split_once('?')
        .unwrap_or((parsed.path.unwrap_or("/"), ""));
    let header = |name: &str| {
        (parsed.headers.iter())
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .and_then(|header| std::str::from_utf8(header.value).ok())
            .map(str::to_owned)
    };
    let Some(path) = decode(path) else {
        return Ok(None);
    };
    let wants_socket = header("upgrade").is_some_and(|to| to.eq_ignore_ascii_case("websocket"));
    Ok(Some(Request {
        path,
        query: query.into(),
        host: header("host").unwrap_or_default().to_ascii_lowercase(),
        origin: header("origin"),
        key: header("sec-websocket-key").filter(|_| wants_socket),
    }))
}

fn answer(mut stream: TcpStream, live: &Arc<Live>) -> std::io::Result<()> {
    let Some(request) = read(&mut stream)? else {
        return reply(&mut stream, "400 Bad Request", "text/plain", "", b"");
    };
    let port = stream.local_addr()?.port();
    let own = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let path = request.path.trim_start_matches('/');
    if own.contains(&request.host) {
        return match (path, request.key) {
            // Any website could try to listen in.
            ("live", Some(key))
                if (request.origin.as_ref()).and_then(|origin| origin.strip_prefix("http://"))
                    == Some(request.host.as_str()) =>
            {
                let asked = (request.query.split('&'))
                    .find_map(|part| part.strip_prefix("design="))
                    .filter(|id| is_id(id));
                accept(&mut stream, &key)?;
                live.feed(stream, asked)
            }
            ("", None) => {
                let policy = format!(
                    "Content-Security-Policy: default-src 'none'; script-src 'self'; \
                     style-src 'unsafe-inline'; connect-src ws://{host}; \
                     frame-src http://*.localhost:{port}; base-uri 'none'\r\n",
                    host = request.host,
                );
                let page = include_bytes!("../web/shell.html");
                reply(
                    &mut stream,
                    "200 OK",
                    "text/html; charset=utf-8",
                    &policy,
                    page,
                )
            }
            ("shell.js", None) => {
                let script = include_bytes!("../web/shell.js");
                reply(
                    &mut stream,
                    "200 OK",
                    "text/javascript; charset=utf-8",
                    "",
                    script,
                )
            }
            _ => missing(&mut stream),
        };
    }
    // Names that some website has pointed here aren't served.
    let design = (request.host.strip_suffix(&format!(".localhost:{port}")))
        .and_then(|id| live.library.get(id).ok());
    match design {
        Some(design) => design_file(&mut stream, live, &design, path, port),
        None => missing(&mut stream),
    }
}

fn design_file(
    stream: &mut TcpStream,
    live: &Live,
    design: &Design,
    path: &str,
    port: u16,
) -> std::io::Result<()> {
    if path == ".veyveytool.js" {
        let script = format!(
            "{}\n{}",
            include_str!("../web/link.js"),
            design.feed.script()
        );
        let kind = "text/javascript; charset=utf-8";
        return reply(stream, "200 OK", kind, "", script.as_bytes());
    }
    let policy = format!(
        "Content-Security-Policy: default-src 'self' data: blob: 'unsafe-inline' 'unsafe-eval'; \
         style-src 'self' data: blob: 'unsafe-inline' https://fonts.googleapis.com; \
         font-src 'self' data: blob: https://fonts.gstatic.com; \
         connect-src 'none'; form-action 'none'; object-src 'none'; base-uri 'self'; \
         frame-ancestors 'self' http://127.0.0.1:{port} http://localhost:{port}\r\n"
    );
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some(file) = (design.feed).file(name, &live.scene(), &design.whole_style(), now_ms()) {
        let kind = "text/html; charset=utf-8";
        return reply(stream, "200 OK", kind, &policy, file.as_bytes());
    }
    match live.library.read(design, path) {
        Some((page, kind)) if kind.starts_with("text/html") => {
            reply(stream, "200 OK", kind, &policy, &linked(&page))
        }
        Some((file, kind)) => reply(stream, "200 OK", kind, &policy, &file),
        None => missing(stream),
    }
}

/// Puts our script in front of all others.
fn linked(page: &[u8]) -> Vec<u8> {
    const SCRIPT: &[u8] = b"<script src=\"/.veyveytool.js\"></script>";
    let find = |start: usize, what: &[u8]| {
        (page[start..].windows(what.len()))
            .position(|part| part.eq_ignore_ascii_case(what))
            .map(|at| start + at)
    };
    // After the doctype, or the page would look different.
    let tag = find(0, b"<head>").or_else(|| find(0, b"<head "));
    let tag = tag.or_else(|| find(0, b"<!doctype"));
    let at = tag.and_then(|tag| find(tag, b">")).map_or(0, |end| end + 1);
    [&page[..at], SCRIPT, &page[at..]].concat()
}

fn missing(stream: &mut TcpStream) -> std::io::Result<()> {
    reply(stream, "404 Not Found", "text/plain", "", b"")
}

fn reply(
    stream: &mut TcpStream,
    status: &str,
    kind: &str,
    more: &str,
    body: &[u8],
) -> std::io::Result<()> {
    // Pages build their pictures again and again.
    let is_lasting = ["image/", "font/"]
        .iter()
        .any(|start| kind.starts_with(start));
    let cache = if is_lasting { "max-age=60" } else { "no-store" };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: {cache}\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nConnection: close\r\n{more}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn accept(stream: &mut TcpStream, key: &str) -> std::io::Result<()> {
    let hash = Sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        BASE64_STANDARD.encode(hash)
    )
}

fn decode(path: &str) -> Option<String> {
    let mut decoded = Vec::new();
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'%' => {
                let digits = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
            }
            byte => byte,
        });
    }
    String::from_utf8(decoded)
        .ok()
        .filter(|path| !path.contains('\0'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FIRST, Feed, Row};
    use serde_json::{Value, json};

    fn ask(port: u16, host: &str, path: &str, more: &str) -> (String, TcpStream) {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\n{more}\r\n"
        )
        .unwrap();
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        (String::from_utf8(head).unwrap(), stream)
    }

    fn body((head, mut stream): (String, TcpStream)) -> (String, String) {
        let mut body = String::new();
        stream.read_to_string(&mut body).unwrap();
        (head, body)
    }

    fn message(stream: &mut TcpStream) -> Value {
        let mut start = [0; 2];
        stream.read_exact(&mut start).unwrap();
        assert_eq!(start[0], 0x81);
        let length = match start[1] {
            126 => {
                let mut length = [0; 2];
                stream.read_exact(&mut length).unwrap();
                usize::from(u16::from_be_bytes(length))
            }
            127 => panic!("too long for a test"),
            short => usize::from(short),
        };
        let mut text = vec![0; length];
        stream.read_exact(&mut text).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn socket(port: u16, origin: &str, query: &str) -> (String, TcpStream) {
        let more = format!(
            "Upgrade: websocket\r\nConnection: Upgrade\r\nOrigin: {origin}\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
        );
        ask(port, "127.0.0.1", &format!("/live{query}"), &more)
    }

    fn started() -> (tempfile::TempDir, Stream) {
        let folder = tempfile::tempdir().unwrap();
        let stream = Stream::start(Library::new(folder.path()), 0).unwrap();
        (folder, stream)
    }

    #[test]
    fn an_open_page_is_told_of_every_change() {
        let (_folder, stream) = started();
        let port = stream.port();
        let (head, mut page) = socket(port, &format!("http://127.0.0.1:{port}"), "");
        // The example of the standard.
        assert!(head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
        stream.choose(FIRST);
        let first = message(&mut page);
        let url = first["design"].as_str().unwrap();
        assert!(
            url.starts_with(&format!("http://{FIRST}.localhost:{port}/?v=")),
            "{url}"
        );
        assert_eq!(stream.connected(), 1);

        stream.show(Scene {
            hits: 3,
            ..Scene::default()
        });
        assert_eq!(message(&mut page)["data"]["scene"]["hits"], 3);
        stream.choose("bar");
        assert!(
            message(&mut page)["design"]
                .as_str()
                .unwrap()
                .contains("//bar.")
        );

        drop(page);
        for _ in 0..100 {
            if stream.connected() == 0 {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("the closed page is still counted");
    }

    #[test]
    fn other_websites_get_nothing() {
        let (_folder, stream) = started();
        let port = stream.port();
        for origin in [
            "https://example.com",
            "null",
            &format!("http://bar.localhost:{port}"),
        ] {
            assert!(socket(port, origin, "").0.contains(" 404 "), "{origin}");
        }
        assert!(ask(port, "example.com", "/", "").0.contains(" 404 "));
        assert!(ask(port, "evil.localhost", "/", "").0.contains(" 404 "));
        assert!(ask(port, "127.0.0.1", "/", "").0.contains(" 200 "));
    }

    #[test]
    fn a_design_is_served_with_its_link_and_can_reach_nothing() {
        let (from, (_folder, stream)) = (tempfile::tempdir().unwrap(), started());
        let page =
            "<!DOCTYPE html><html><HEAD lang=x><script>new WebSocket('ws://localhost:16200')";
        std::fs::write(from.path().join("a.html"), page).unwrap();
        assert_eq!(Feed::guess(page), Some(Feed::AutoHitCounter));
        let feed = Feed::AutoHitCounter;
        let design = (stream.library())
            .add("A", feed, from.path(), "a.html".as_ref(), json!({}))
            .unwrap();
        let (port, host) = (stream.port(), format!("{}.localhost", design.id));
        let (head, text) = body(ask(port, &host, "/a.html?v=0", ""));
        assert!(head.contains("connect-src 'none'"));
        assert!(text.contains("<HEAD lang=x><script src=\"/.veyveytool.js\"></script><script>new"));
        let (_, script) = body(ask(port, &host, "/.veyveytool.js", ""));
        assert!(script.contains("window.WebSocket = class"));
        for path in [
            "/../design.json",
            "/%2e%2e/design.json",
            "/design.json",
            "/",
        ] {
            assert!(ask(port, &host, path, "").0.contains(" 404 "), "{path}");
        }
    }

    #[test]
    fn a_page_of_hit_counter_manager_finds_its_file() {
        let (from, (_folder, stream)) = (tempfile::tempdir().unwrap(), started());
        std::fs::create_dir(from.path().join("Designs")).unwrap();
        std::fs::write(from.path().join("Designs/a.html"), "../HitCounter.html").unwrap();
        let page = "Designs/a.html".as_ref();
        (stream.library())
            .add("A", Feed::HitCounterManager, from.path(), page, json!({}))
            .unwrap();
        stream.show(Scene {
            splits: vec![Row {
                name: "Vordt".into(),
                ..Row::default()
            }],
            ..Scene::default()
        });
        let (_, file) = body(ask(stream.port(), "a.localhost", "/HitCounter.html", ""));
        assert!(file.contains("var data = {") && file.contains("[\"Vordt\",0,0,0,1,0,0,0,false]"));
    }
}
