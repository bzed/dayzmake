//! The read-only server of a finished sheet, asked with raw requests on a free port of loopback.
#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "tests; a failure is the point"
)]

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dayzmake::serve::{Limits, Server, Version, serve};
use dayzmake::sheet::{Manifest, ManifestFile};
use tempfile::TempDir;

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const SCRIPT: &str = "text/javascript; charset=utf-8";
const SVG: &str = "image/svg+xml";
const WEBP: &str = "image/webp";

const STYLE: &str = "a/0000000000000000000000000000000000000001.css";
const CODE: &str = "a/0000000000000000000000000000000000000002.js";
const PICTURE: &str = "img/0000000000000000000000000000000000000003.webp";
const PLAN: &str = "plan/0000000000000000000000000000000000000004.svg";
const MODEL: &str = "m/house_0123456789012345678901234567890123456789.html";
const BIG: &str = "img/0000000000000000000000000000000000000005.webp";
const HOUR: Duration = Duration::from_hours(1);
/// Far more than the buffers of two sockets hold.
const BIG_SIZE: usize = 64 * 1024 * 1024;

const POLICY: &str = "default-src 'none'; img-src 'self'; style-src 'self'; script-src 'self'; \
                      base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const SVG_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";

fn files() -> Vec<(&'static str, Vec<u8>, &'static str)> {
    vec![
        ("index.html", b"<p>index</p>".to_vec(), HTML),
        (MODEL, b"<p>house</p>".to_vec(), HTML),
        (STYLE, b"p{}".to_vec(), CSS),
        (CODE, b"void 0;".to_vec(), SCRIPT),
        (PICTURE, b"RIFF".to_vec(), WEBP),
        (PLAN, b"<svg/>".to_vec(), SVG),
    ]
}

fn write(folder: &Path, files: &[(&str, Vec<u8>, &str)]) -> Manifest {
    let mut manifest = Manifest::default();
    for (path, body, content_type) in files {
        let target = folder.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, body).unwrap();
        manifest
            .files
            .insert((*path).to_string(), ManifestFile::new(body, *content_type));
    }
    manifest
}

struct Site {
    dir: TempDir,
    manifest: Manifest,
    current: Arc<Mutex<Arc<Version>>>,
    address: SocketAddr,
    server: Server,
}

impl Site {
    fn folder(&self) -> std::path::PathBuf {
        self.dir.path().join("site")
    }
}

fn start_on(address: &str, limits: Limits, more: &[(&str, Vec<u8>, &str)]) -> Site {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("site");
    let mut all = files();
    all.extend(more.iter().cloned());
    let manifest = write(&folder, &all);
    fs::write(folder.join("sheet.json"), "{}").unwrap();
    fs::write(folder.join("sheet.partial"), "").unwrap();
    fs::write(dir.path().join("secret"), "SECRET").unwrap();
    let current = Arc::new(Mutex::new(Arc::new(Version::new(&folder, &manifest, None))));
    let listener = TcpListener::bind(address).unwrap();
    let address = listener.local_addr().unwrap();
    let server = serve(listener, Arc::clone(&current), limits).unwrap();
    Site {
        dir,
        manifest,
        current,
        address,
        server,
    }
}

fn start_with(limits: Limits) -> Site {
    start_on("127.0.0.1:0", limits, &[])
}

fn start() -> Site {
    start_with(Limits::default())
}

fn big() -> (&'static str, Vec<u8>, &'static str) {
    (BIG, vec![7; BIG_SIZE], WEBP)
}

fn connect(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    // only so that a broken server fails a test and does not hang it
    let limit = Some(Duration::from_secs(20));
    stream.set_read_timeout(limit).unwrap();
    stream.set_write_timeout(limit).unwrap();
    stream
}

struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(n, _)| n == name);
        let value = found.next().map(|(_, value)| value.as_str());
        assert!(found.next().is_none(), "{name} twice");
        value
    }
}

fn parse(bytes: &[u8]) -> Answer {
    let end = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or_else(|| panic!("no head in {:?}", String::from_utf8_lossy(bytes)));
    let head = std::str::from_utf8(&bytes[..end]).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap().split(' ').nth(1).unwrap();
    let headers = lines
        .map(|line| {
            let (name, value) = line.split_once(':').unwrap();
            (name.to_ascii_lowercase(), value.trim().to_string())
        })
        .collect();
    Answer {
        status: status.parse().unwrap(),
        headers,
        body: bytes[end + 4..].to_vec(),
    }
}

/// Sends the bytes and reads until the server closes.
fn exchange(address: SocketAddr, request: &[u8]) -> Vec<u8> {
    let mut stream = connect(address);
    stream.write_all(request).unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    bytes
}

fn ask_with(address: SocketAddr, method: &str, path: &str, more: &str) -> Answer {
    let request = format!("{method} {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{more}\r\n");
    parse(&exchange(address, request.as_bytes()))
}

fn ask(address: SocketAddr, path: &str) -> Answer {
    ask_with(address, "GET", path, "")
}

/// Reads one answer with a `Content-Length` and leaves the connection open.
fn read_one(stream: &mut TcpStream) -> Answer {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while !bytes.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    let mut answer = parse(&bytes);
    let length = answer.header("content-length").unwrap().parse().unwrap();
    answer.body = vec![0; length];
    stream.read_exact(&mut answer.body).unwrap();
    answer
}

/// Reads until the end or an error, which a reset connection gives: `ConnectionAborted` on Windows.
fn read_rest(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    match stream.read_to_end(&mut bytes) {
        Ok(_) => {}
        Err(why) => assert!(
            matches!(
                why.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ),
            "{why}"
        ),
    }
    bytes
}

/// Asks on new connections until one gets an answer, which it does when the server has a free place.
fn wait_for_a_place(address: SocketAddr) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let mut stream = connect(address);
        // the server can close before the request is written
        let _ = stream.write_all(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n");
        let bytes = read_rest(&mut stream);
        if bytes.starts_with(b"HTTP/1.1 200") {
            return;
        }
        assert_eq!(bytes, b"");
        assert!(Instant::now() < until, "no place becomes free");
        // a pause between the tries, so that they do not use up the ports
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn get_and_head() {
    let site = start();
    for (path, body, content_type) in files() {
        let get = ask(site.address, &format!("/{path}"));
        assert_eq!(get.status, 200, "{path}");
        assert_eq!(get.body, body);
        assert_eq!(get.header("content-type"), Some(content_type));
        let length = body.len().to_string();
        assert_eq!(get.header("content-length"), Some(length.as_str()));
        let etag = format!("\"{}\"", site.manifest.files[path].sha1);
        assert_eq!(get.header("etag"), Some(etag.as_str()));
        let cache = if content_type == HTML {
            "no-cache"
        } else {
            "public, max-age=31536000, immutable"
        };
        assert_eq!(get.header("cache-control"), Some(cache));
        assert_eq!(get.header("server"), None);
        let head = ask_with(site.address, "HEAD", &format!("/{path}"), "");
        assert_eq!(head.status, 200);
        assert_eq!(head.body, b"");
        assert_eq!(head.header("content-length"), Some(length.as_str()));
        assert_eq!(head.header("etag"), Some(etag.as_str()));
    }
}

#[test]
fn one_connection_serves_several_requests() {
    let site = start();
    let mut stream = connect(site.address);
    for _ in 0..3 {
        stream
            .write_all(b"GET /index.html HTTP/1.1\r\nHost: anything\r\n\r\n")
            .unwrap();
        assert_eq!(read_one(&mut stream).body, b"<p>index</p>");
    }
}

#[test]
fn the_root_is_the_index() {
    let site = start();
    let answer = ask(site.address, "/");
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, b"<p>index</p>");
    assert_eq!(answer.header("content-type"), Some(HTML));
    assert_eq!(ask(site.address, "http://other/index.html").status, 200);
}

#[test]
fn unknown_paths_are_404() {
    let site = start();
    for path in [
        "/nothing",
        "/../secret",
        "/%2e%2e/secret",
        "/a/../../secret",
        "//etc/passwd",
        "//index.html",
        "/index.html/",
        "/INDEX.HTML",
        "/index%2ehtml",
        "/sheet.json",
        "/sheet.partial",
        "/a\\..\\..\\secret",
        "/%00",
        "/index.html%00",
        "/a",
        "/a/",
        "*",
    ] {
        let answer = ask(site.address, path);
        assert_eq!(answer.status, 404, "{path}");
        assert_eq!(answer.body, b"not found\n", "{path}");
    }
    assert_eq!(ask(site.address, "/index.html?x=/../secret").status, 200);
    assert_eq!(ask(site.address, "/?").status, 200);
    // a raw NUL is no request at all
    let bytes = exchange(site.address, b"GET /\0 HTTP/1.1\r\n\r\n");
    assert!(bytes.is_empty() || bytes.starts_with(b"HTTP/1.1 400"));
}

#[test]
fn only_the_paths_of_a_sheet_are_served() {
    let site = start();
    let folder = site.folder();
    let mut manifest = site.manifest.clone();
    for path in ["../secret", "sheet.json", "sheet.partial", "other.txt"] {
        let body = fs::read(folder.join(path)).unwrap_or_default();
        manifest
            .files
            .insert(path.to_string(), ManifestFile::new(&body, HTML));
    }
    // a content type that a sheet does not have, and one that is no header value
    for content_type in ["application/x-other", "text/html\r\nX-Other: 1"] {
        manifest.files.insert(
            "index.html".to_string(),
            ManifestFile::new(b"<p>index</p>", content_type),
        );
        *site.current.lock().unwrap() = Arc::new(Version::new(&folder, &manifest, None));
        assert_eq!(ask(site.address, "/index.html").status, 404);
    }
    for path in ["/../secret", "/sheet.json", "/sheet.partial", "/other.txt"] {
        assert_eq!(ask(site.address, path).status, 404, "{path}");
    }
}

#[test]
fn other_methods_are_405() {
    let site = start();
    for method in [
        "POST", "PUT", "DELETE", "OPTIONS", "TRACE", "PATCH", "get", "BREW",
    ] {
        for path in ["/index.html", "/nothing"] {
            let answer = ask_with(site.address, method, path, "");
            assert_eq!(answer.status, 405, "{method} {path}");
            assert_eq!(answer.header("allow"), Some("GET, HEAD"));
        }
    }
    assert_eq!(ask_with(site.address, "CONNECT", "x:80", "").status, 405);
}

#[test]
fn a_body_is_not_read() {
    let site = start();
    for (method, status) in [("POST", 405), ("GET", 200)] {
        for length in ["Content-Length: 1000000000", "Transfer-Encoding: chunked"] {
            // no byte of the body follows, and the request does not ask to close
            let request =
                format!("{method} / HTTP/1.1\r\n{length}\r\nExpect: 100-continue\r\n\r\n");
            let answer = parse(&exchange(site.address, request.as_bytes()));
            assert_eq!(answer.status, status, "{method} {length}");
            assert_eq!(answer.header("connection"), Some("close"));
        }
    }
}

#[test]
fn a_long_head_is_refused() {
    let site = start();
    let long = "a".repeat(20 * 1024);
    for request in [
        format!("GET / HTTP/1.1\r\nX-Long: {long}\r\n\r\n"),
        format!("GET /{long} HTTP/1.1\r\n\r\n"),
        format!("GET / HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(200)),
    ] {
        let mut stream = connect(site.address);
        // the server can close while the request is written
        let _ = stream.write_all(request.as_bytes());
        let bytes = read_rest(&mut stream);
        assert!(bytes.is_empty() || bytes.starts_with(b"HTTP/1.1 431"));
    }
    assert_eq!(ask(site.address, "/").status, 200);
}

#[test]
fn a_slow_head_is_closed() {
    let mut limits = Limits::default();
    limits.head_time = Duration::from_millis(50);
    // far above the time that the client waits, so that only the time for the head can close
    limits.idle_time = HOUR;
    let site = start_with(limits);
    assert_eq!(exchange(site.address, b"GET / HT"), b"");
}

#[test]
fn the_time_for_a_head_does_not_cut_an_answer() {
    let mut limits = Limits::default();
    limits.head_time = Duration::from_secs(2);
    let site = start_on("127.0.0.1:0", limits, &[big()]);
    let mut stream = connect(site.address);
    let request = format!("GET /{BIG} HTTP/1.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = vec![0; 1024];
    stream.read_exact(&mut bytes).unwrap();
    // this is what the client does, not a wait for the server: it stops for longer than the time for a head
    std::thread::sleep(limits.head_time + Duration::from_secs(1));
    stream.read_to_end(&mut bytes).unwrap();
    assert_eq!(parse(&bytes).body.len(), BIG_SIZE);
}

#[test]
fn a_silent_connection_is_closed() {
    let mut limits = Limits::default();
    limits.idle_time = Duration::from_millis(50);
    // far above the time that the client waits, so that only the time without bytes can close
    limits.head_time = HOUR;
    let site = start_with(limits);
    assert_eq!(exchange(site.address, b""), b"");
}

#[test]
fn a_client_that_never_reads_loses_its_place() {
    let mut limits = Limits::default();
    limits.connections = 1;
    // long enough that a slow machine does not end the connection before the client reads the first bytes
    limits.idle_time = Duration::from_secs(2);
    let site = start_on("127.0.0.1:0", limits, &[big()]);
    let mut stream = connect(site.address);
    // with a second request behind the first, the server does not wait for bytes from the client, so the wait
    // for the client to take the answer is the only one
    let request = format!("GET /{BIG} HTTP/1.1\r\n\r\n").repeat(2);
    stream.write_all(request.as_bytes()).unwrap();
    // the answer has started, so the place is taken
    stream.read_exact(&mut [0; 16]).unwrap();
    wait_for_a_place(site.address);
    assert!(read_rest(&mut stream).len() < BIG_SIZE);
}

#[test]
fn the_connection_limit_holds() {
    let mut limits = Limits::default();
    limits.connections = 1;
    let site = start_with(limits);
    let mut first = connect(site.address);
    first.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    assert_eq!(read_one(&mut first).status, 200);
    let mut second = connect(site.address);
    let _ = second.write_all(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n");
    assert_eq!(read_rest(&mut second), b"");
    first.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    assert_eq!(read_one(&mut first).status, 200);
    drop(first);
    wait_for_a_place(site.address);
}

#[test]
fn an_etag_gives_304() {
    let site = start();
    let sha1 = &site.manifest.files["index.html"].sha1;
    for value in [
        format!("\"{sha1}\""),
        format!("W/\"{sha1}\""),
        format!("\"other\", \"{sha1}\""),
        "*".to_string(),
    ] {
        for method in ["GET", "HEAD"] {
            let more = format!("If-None-Match: {value}\r\n");
            let answer = ask_with(site.address, method, "/", &more);
            assert_eq!(answer.status, 304, "{method} {value}");
            assert_eq!(answer.body, b"");
            assert_eq!(answer.header("etag"), Some(format!("\"{sha1}\"").as_str()));
            assert_eq!(answer.header("cache-control"), Some("no-cache"));
        }
    }
    let answer = ask_with(site.address, "GET", "/", "If-None-Match: \"other\"\r\n");
    assert_eq!(answer.status, 200);
    let answer = ask_with(site.address, "GET", "/nothing", "If-None-Match: *\r\n");
    assert_eq!(answer.status, 404);
}

#[test]
fn every_answer_has_the_headers() {
    let site = start();
    let address = site.address;
    let plan = format!("/{PLAN}");
    let answers = [
        (ask(address, "/"), POLICY),
        (ask(address, &format!("/{STYLE}")), POLICY),
        (ask(address, &format!("/{CODE}")), POLICY),
        (ask(address, &format!("/{PICTURE}")), POLICY),
        (ask(address, &plan), SVG_POLICY),
        (ask_with(address, "HEAD", &plan, ""), SVG_POLICY),
        (
            ask_with(address, "GET", &plan, "If-None-Match: *\r\n"),
            SVG_POLICY,
        ),
        (ask(address, "/nothing"), POLICY),
        (ask_with(address, "POST", &plan, ""), POLICY),
    ];
    for (answer, policy) in answers {
        let status = answer.status;
        assert_eq!(
            answer.header("content-security-policy"),
            Some(policy),
            "{status}"
        );
        assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(answer.header("referrer-policy"), Some("no-referrer"));
        assert!(answer.header("content-type").is_some(), "{status}");
        assert_eq!(answer.header("set-cookie"), None);
        assert_eq!(answer.header("access-control-allow-origin"), None);
        assert_eq!(answer.header("server"), None);
    }
}

#[test]
fn a_deleted_file_is_404_and_the_server_goes_on() {
    let site = start();
    fs::remove_file(site.folder().join("index.html")).unwrap();
    fs::write(site.folder().join(STYLE), "another size").unwrap();
    fs::remove_file(site.folder().join(CODE)).unwrap();
    fs::create_dir(site.folder().join(CODE)).unwrap();
    for path in ["/", &format!("/{STYLE}"), &format!("/{CODE}")] {
        assert_eq!(ask(site.address, path).status, 404, "{path}");
        assert_eq!(ask_with(site.address, "HEAD", path, "").status, 404);
    }
    assert_eq!(ask(site.address, &format!("/{MODEL}")).status, 200);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_404() {
    use std::os::unix::fs::symlink;
    let site = start();
    let folder = site.folder();
    let outside = site.dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    // the same size as the file of the sheet
    fs::write(outside.join("page"), "<p>SECRT</p>").unwrap();
    fs::remove_file(folder.join("index.html")).unwrap();
    symlink(outside.join("page"), folder.join("index.html")).unwrap();
    assert_eq!(ask(site.address, "/").status, 404);
    // a folder that is a link, with a file of the right name and size
    let name = MODEL.strip_prefix("m/").unwrap();
    fs::write(outside.join(name), "<p>SECRT</p>").unwrap();
    fs::remove_dir_all(folder.join("m")).unwrap();
    symlink(&outside, folder.join("m")).unwrap();
    assert_eq!(ask(site.address, &format!("/{MODEL}")).status, 404);
}

#[test]
fn a_swap_during_a_download_does_not_break_it() {
    let site = start_on("127.0.0.1:0", Limits::default(), &[big()]);
    let mut stream = connect(site.address);
    let request = format!("GET /{BIG} HTTP/1.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = vec![0; 1024];
    stream.read_exact(&mut bytes).unwrap();

    let folder = site.folder();
    let next = write(&folder, &[("index.html", b"<p>next</p>".to_vec(), HTML)]);
    {
        let mut current = site.current.lock().unwrap();
        *current = Arc::new(Version::new(&folder, &next, Some(&current)));
    }
    // the files of the earlier version that have their hash in the name are still served
    assert_eq!(ask(site.address, "/").body, b"<p>next</p>");
    assert_eq!(ask(site.address, &format!("/{STYLE}")).body, b"p{}");
    assert_eq!(ask(site.address, &format!("/{MODEL}")).status, 404);
    // and only those of the one before
    {
        let mut current = site.current.lock().unwrap();
        *current = Arc::new(Version::new(&folder, &next, Some(&current)));
    }
    assert_eq!(ask(site.address, &format!("/{STYLE}")).status, 404);
    fs::remove_file(folder.join(BIG)).unwrap();

    stream.read_to_end(&mut bytes).unwrap();
    let answer = parse(&bytes);
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body.len(), BIG_SIZE);
    assert!(answer.body.iter().all(|byte| *byte == 7));
}

#[test]
fn a_file_that_shrinks_during_a_download_closes_the_connection() {
    let site = start_on("127.0.0.1:0", Limits::default(), &[big()]);
    let mut stream = connect(site.address);
    let request = format!("GET /{BIG} HTTP/1.1\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = vec![0; 1024];
    stream.read_exact(&mut bytes).unwrap();
    let file = fs::OpenOptions::new()
        .write(true)
        .open(site.folder().join(BIG))
        .unwrap();
    file.set_len(1).unwrap();
    bytes.extend(read_rest(&mut stream));
    assert!(parse(&bytes).body.len() < BIG_SIZE);
}

#[test]
fn a_file_that_grows_during_a_download_closes_the_connection() {
    let site = start_on("127.0.0.1:0", Limits::default(), &[big()]);
    let mut stream = connect(site.address);
    let request = format!("GET /{BIG} HTTP/1.1\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = vec![0; 1024];
    stream.read_exact(&mut bytes).unwrap();
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(site.folder().join(BIG))
        .unwrap();
    file.write_all(&[7]).unwrap();
    bytes.extend(read_rest(&mut stream));
    assert!(parse(&bytes).body.len() < BIG_SIZE);
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_opened_is_503() {
    use std::os::unix::fs::PermissionsExt as _;
    let site = start();
    let folder = site.folder();
    let allow = |path: &str, mode| {
        fs::set_permissions(folder.join(path), fs::Permissions::from_mode(mode)).unwrap();
    };
    allow("index.html", 0);
    // the user root opens all files, so there is nothing to test
    if fs::File::open(folder.join("index.html")).is_ok() {
        return;
    }
    // a folder that cannot be searched, so the server cannot look at the file
    allow("m", 0);
    let answers = [
        ask(site.address, "/"),
        ask(site.address, &format!("/{MODEL}")),
        ask_with(site.address, "HEAD", "/", ""),
    ];
    // so that the temporary folder can be removed
    allow("m", 0o700);
    for answer in &answers {
        assert_eq!(answer.status, 503);
        assert_eq!(answer.header("content-security-policy"), Some(POLICY));
        assert_eq!(answer.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(answer.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(answer.header("cache-control"), Some("no-cache"));
        assert_eq!(answer.header("etag"), None);
    }
    assert_eq!(answers[0].body, b"unavailable\n");
    assert_eq!(answers[2].body, b"");
    allow("index.html", 0o600);
    assert_eq!(ask(site.address, "/").status, 200);
}

#[test]
fn a_broken_request_does_not_stop_the_server() {
    let site = start();
    for request in [
        &b"\x16\x03\x01\x02\x00"[..],
        b"GET / HTTP/9.9\r\n\r\n",
        b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n",
        b"GET / HTTP/1.1\r\nContent-Length: x\r\n\r\n",
    ] {
        let mut stream = connect(site.address);
        stream.write_all(request).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let bytes = read_rest(&mut stream);
        assert!(
            bytes.is_empty() || bytes.starts_with(b"HTTP/1."),
            "{bytes:?}"
        );
        assert!(!bytes.windows(12).any(|w| w == b"<p>index</p>"));
    }
    drop(connect(site.address));
    assert_eq!(ask(site.address, "/").status, 200);
}

#[test]
fn drop_stops_the_server_with_open_connections() {
    let site = start_on("127.0.0.1:0", Limits::default(), &[big()]);
    let mut silent = connect(site.address);
    let mut download = connect(site.address);
    let request = format!("GET /{BIG} HTTP/1.1\r\n\r\n");
    download.write_all(request.as_bytes()).unwrap();
    download.read_exact(&mut [0; 16]).unwrap();
    let started = Instant::now();
    drop(site.server);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(read_rest(&mut download).len() < BIG_SIZE);
    assert_eq!(read_rest(&mut silent), b"");
    assert!(TcpStream::connect(site.address).is_err());
}

#[test]
fn an_ipv6_listener_works() {
    // a machine without IPv6 has no such address
    if TcpListener::bind("[::1]:0").is_err_and(|e| e.kind() == ErrorKind::AddrNotAvailable) {
        return;
    }
    let site = start_on("[::1]:0", Limits::default(), &[]);
    assert_eq!(ask(site.address, "/").status, 200);
}

#[test]
fn serve_uses_no_other_part() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/serve");
    let mut read = 0;
    for entry in fs::read_dir(folder).unwrap() {
        let source = fs::read_to_string(entry.unwrap().path()).unwrap();
        for part in [
            "crate::api",
            "crate::{",
            "commands",
            "mcp",
            "dayzmake_core::index",
            "dayzmake_core::render",
            "dayzmake_core::{",
        ] {
            assert!(!source.contains(part), "src/serve names {part}");
        }
        read += 1;
    }
    assert!(read >= 2);
}
