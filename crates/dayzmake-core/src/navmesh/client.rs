//! A TCP client for the navmesh data server (spec 3.1, 3.6).
//!
//! IPv4 only, `TCP_NODELAY`, one outstanding request per connection. A connect that the server refuses,
//! resets or aborts, and a request that fails on the network, is retried on a fresh connection
//! ([`RetryPolicy`]); a malformed answer is not.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::navmesh::wire::{DEFAULT_PORT, TileInput, WorldParams, encode_tile_request};

const MSG_WORLD_PARAMS_REQUEST: u32 = 2;
const MSG_TILE_REQUEST: u32 = 3;
const MSG_WORLD_PARAMS: u32 = 4;
const MSG_TILE: u32 = 5;
/// Largest frame length field the server may send (spec 3.1).
pub(crate) const MAX_FRAME: u32 = 1 << 30;
/// Frames are read in chunks of at most this size, so a hostile length never allocates at once.
pub(crate) const READ_CHUNK: usize = 16 << 20;

/// How the client connects, and how it retries a refused connect and a failed request.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RetryPolicy {
    /// Attempts per step (the first try included): a connect, a world params request or a tile.
    pub attempts: u32,
    /// After failed attempt `n` (counting from 0) the client waits `delay_unit * (n + 1)`. With the
    /// defaults (5 attempts, 1 s) that is 1, 2, 3 and 4 s: 10 s of waiting in all. Every attempt can also
    /// take up to `connect_timeout` to connect, so a host that does not answer at all costs up to
    /// 5 * `connect_timeout` more.
    pub delay_unit: Duration,
    /// Connect timeout.
    pub connect_timeout: Duration,
    /// How long each receive waits for a complete message.
    pub recv_timeout: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            attempts: 5,
            delay_unit: Duration::from_secs(1),
            connect_timeout: Duration::from_secs(10),
            recv_timeout: Duration::from_secs(600),
        }
    }
}

/// A data server address: a host name or IPv4 address and a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    name: String,
    port: u16,
}

impl Host {
    /// Parses `host` or `host:port`; the port defaults to [`DEFAULT_PORT`].
    ///
    /// # Errors
    ///
    /// Fails for an empty host or port, a port that is not a number in `1..=65535`, and more than
    /// one `:` (IPv6 is not supported).
    pub fn parse(text: &str) -> io::Result<Self> {
        let (name, port) = match text.split_once(':') {
            None => (text, DEFAULT_PORT),
            Some((name, port)) => {
                let port = port
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or_else(|| error!("invalid port in host \"{text}\""))?;
                (name, port)
            }
        };
        if name.is_empty() || name.contains(':') {
            return Err(error!("invalid host \"{text}\""));
        }
        Ok(Self {
            name: name.to_owned(),
            port,
        })
    }

    /// The host name or address.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The port.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.name, self.port)
    }
}

/// Why fetching a tile failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum FetchError {
    /// A network-class failure (connect, send, receive, timeout, peer closed, invalid frame, wrong
    /// message, wrong tile, unknown cell class) that persisted through every attempt.
    Network(io::Error),
    /// The tile payload is malformed. Not retried.
    Wire(io::Error),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(e) | Self::Wire(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for FetchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Network(e) | Self::Wire(e) => Some(e),
        }
    }
}

/// Reads `len` bytes in chunks of at most 16 MiB; the buffer only grows as data arrives.
pub(crate) fn read_chunked(r: &mut impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    while out.len() < len {
        let want = (len - out.len()).min(READ_CHUNK);
        let before = out.len();
        let got = r
            .take(u64::try_from(want).unwrap_or(u64::MAX))
            .read_to_end(&mut out)?;
        if got != want || out.len() != before + want {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "frame truncated",
            ));
        }
    }
    Ok(out)
}

/// Reads one frame: `u32 length`, `u32 messageId`, `length - 4` payload bytes.
///
/// # Errors
///
/// "invalid frame length N" for a length below 4 or above 2^30; an I/O error when the stream ends.
pub(crate) fn read_frame(r: &mut impl Read) -> io::Result<(u32, Vec<u8>)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head[..4])?;
    let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    if !(4..=MAX_FRAME).contains(&length) {
        return Err(error!("invalid frame length {length}"));
    }
    r.read_exact(&mut head[4..])?;
    let id = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let payload_len =
        usize::try_from(length - 4).map_err(|_| error!("invalid frame length {length}"))?;
    Ok((id, read_chunked(r, payload_len)?))
}

/// Writes one frame.
pub(crate) fn write_frame(w: &mut impl Write, id: u32, payload: &[u8]) -> io::Result<()> {
    let length = payload
        .len()
        .checked_add(4)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n <= MAX_FRAME)
        .ok_or_else(|| error!("frame too large"))?;
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(payload);
    w.write_all(&out)?;
    w.flush()
}

/// A reader that gives every `read` only the time left until the message deadline, so the receive
/// timeout covers the whole message and not each `read` call.
struct DeadlineReader<'a> {
    stream: &'a TcpStream,
    /// `None` when the deadline is not representable (a huge timeout): no limit.
    deadline: Option<Instant>,
}

impl Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "receive timed out"))?;
            self.stream
                .set_read_timeout(Some(at_least_a_millisecond(left)))?;
        }
        // An expired socket timeout is `WouldBlock` on Unix and `TimedOut` on Windows.
        self.stream.read(buf).map_err(|e| match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                io::Error::new(io::ErrorKind::TimedOut, "receive timed out")
            }
            _ => e,
        })
    }
}

/// A connection to a data server.
#[derive(Debug)]
pub struct Client {
    host: Host,
    policy: RetryPolicy,
    stream: Option<TcpStream>,
    /// The last failed try got a complete answer that was wrong (not a tile, the wrong tile, an unknown
    /// cell class), as opposed to a connect, send or receive failure.
    answer_failed: bool,
}

/// Names the server in an I/O error of an exchange; a stream that ends is "closed by the server".
fn with_host(e: &io::Error, target: &str) -> io::Error {
    let kind = e.kind();
    if kind == io::ErrorKind::UnexpectedEof {
        io::Error::new(kind, format!("connection to {target} closed by the server"))
    } else {
        io::Error::new(kind, format!("{target}: {e}"))
    }
}

fn at_least_a_millisecond(d: Duration) -> Duration {
    d.max(Duration::from_millis(1))
}

/// Whether a failed step can succeed on a second try: the port refused, reset or aborted the connection,
/// the server closed it, or the write hit a pipe that the server broke. A name that does not resolve and
/// a timeout are not retried: a timeout is not a port that flaps, and the default receive timeout (10
/// minutes) would make five attempts wait an hour.
fn is_transient(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
    )
}

/// Adds how many attempts a step made to its last error. One attempt keeps the message unchanged.
fn with_attempts(e: io::Error, attempts: u32) -> io::Error {
    if attempts < 2 {
        return e;
    }
    io::Error::new(e.kind(), format!("{e} (after {attempts} attempts)"))
}

/// Runs `attempt` until it succeeds, until it fails with an error that is not transient, or until
/// `policy.attempts` tries are used up. After failed try `n` (counting from 1) it calls
/// `wait(delay_unit * n)`; there is no wait after the last try.
fn retry_transient<T>(
    policy: &RetryPolicy,
    mut attempt: impl FnMut() -> io::Result<T>,
    mut wait: impl FnMut(Duration),
) -> io::Result<T> {
    let attempts = policy.attempts.max(1);
    let mut tries = 0u32;
    loop {
        tries += 1;
        match attempt() {
            Ok(value) => return Ok(value),
            Err(e) if tries < attempts && is_transient(&e) => {
                wait(policy.delay_unit.saturating_mul(tries));
            }
            Err(e) => return Err(with_attempts(e, tries)),
        }
    }
}

fn open(host: &Host, policy: &RetryPolicy) -> io::Result<TcpStream> {
    let target = host.to_string();
    let hint = "start DayZDiag_x64.exe with -server -startNavmeshDataServer";
    let addr: SocketAddr = (host.name.as_str(), host.port)
        .to_socket_addrs()
        .map_err(|e| error!("cannot resolve {target}: {e}"))?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| error!("no IPv4 address for {target}"))?;
    let stream = TcpStream::connect_timeout(&addr, at_least_a_millisecond(policy.connect_timeout))
        .map_err(|e| {
            // The kind is kept, so `retry_transient` sees a refused connection.
            io::Error::new(e.kind(), format!("cannot connect to {target}: {e}; {hint}"))
        })?;
    stream.set_nodelay(true)?;
    let t = Some(at_least_a_millisecond(policy.recv_timeout));
    stream.set_read_timeout(t)?;
    stream.set_write_timeout(t)?;
    Ok(stream)
}

impl Client {
    /// Connects to `host`.
    ///
    /// A connect that the server refuses, resets or aborts is tried again after `delay_unit * (n + 1)`,
    /// `policy.attempts` times in all: the data server's port flaps while DayZDiag's world loads. An
    /// attempt that cannot be made within `connect_timeout`, and a name that does not resolve, is final.
    ///
    /// # Errors
    ///
    /// Fails when the name does not resolve to an IPv4 address or the connection fails. The message
    /// names `host:port`, says to start `DayZDiag_x64.exe` with `-server -startNavmeshDataServer`, and
    /// gives the number of attempts when there was more than one.
    pub fn connect(host: &Host, policy: &RetryPolicy) -> io::Result<Self> {
        Ok(Self {
            host: host.clone(),
            policy: policy.clone(),
            stream: Some(retry_transient(
                policy,
                || open(host, policy),
                std::thread::sleep,
            )?),
            answer_failed: false,
        })
    }

    /// A client that has not connected yet: the first request connects. The connect here is one try, not
    /// a [`Client::connect`] retry, because [`Client::tile`] already repeats the whole request: the
    /// attempts of a tile stay `policy.attempts` in all.
    pub(crate) fn lazy(host: &Host, policy: &RetryPolicy) -> Self {
        Self {
            host: host.clone(),
            policy: policy.clone(),
            stream: None,
            answer_failed: false,
        }
    }

    /// Whether the last failure of [`Client::tile`] was a complete but wrong answer. The frame was read
    /// whole, so the stream is in sync (and the failed try closed the connection anyway): the fault is the
    /// tile's, not the connection's.
    pub(crate) fn last_failure_was_answer(&self) -> bool {
        self.answer_failed
    }

    /// Requests the world params.
    ///
    /// A connection that the server refuses, resets, closes or breaks is tried again on a fresh
    /// connection after `delay_unit * (n + 1)`, `policy.attempts` times in all (the port flaps while
    /// DayZDiag's world loads). A malformed answer, and an answer that is not the world params, is final.
    ///
    /// # Errors
    ///
    /// Fails on I/O errors, on an answer that is not message 4 ("expected world params, got message
    /// N") and on a malformed or wrong-version payload. The message of the last I/O error gives the
    /// number of attempts when there was more than one.
    pub fn world_params(&mut self) -> io::Result<WorldParams> {
        let policy = self.policy.clone();
        retry_transient(
            &policy,
            || {
                let result =
                    self.exchange(MSG_WORLD_PARAMS_REQUEST, &[])
                        .and_then(|(id, payload)| {
                            if id == MSG_WORLD_PARAMS {
                                WorldParams::parse_message(&payload)
                            } else {
                                Err(error!("expected world params, got message {id}"))
                            }
                        });
                if result.is_err() {
                    self.stream = None;
                }
                result
            },
            std::thread::sleep,
        )
    }

    /// Fetches tile `(x, z)`.
    ///
    /// A network-class failure closes the connection, waits `delay_unit * (attempt + 1)` and retries
    /// on a fresh connection; the last allowed attempt's failure is final ([`FetchError::Network`]).
    /// A malformed payload is a [`FetchError::Wire`] at once.
    ///
    /// # Errors
    ///
    /// See above. The answer must carry the requested `(x, z)` and a cell class that exists in
    /// `world`.
    pub fn tile(&mut self, x: i32, z: i32, world: &WorldParams) -> Result<TileInput, FetchError> {
        let attempts = self.policy.attempts.max(1);
        let mut attempt = 0u32;
        loop {
            match self.try_tile(x, z, world) {
                Ok(t) => return Ok(t),
                Err(e @ FetchError::Wire(_)) => return Err(e),
                Err(FetchError::Network(e)) => {
                    self.stream = None;
                    attempt += 1;
                    if attempt >= attempts {
                        return Err(FetchError::Network(e));
                    }
                    std::thread::sleep(self.policy.delay_unit.saturating_mul(attempt));
                }
            }
        }
    }

    fn try_tile(&mut self, x: i32, z: i32, world: &WorldParams) -> Result<TileInput, FetchError> {
        self.answer_failed = false;
        let request = encode_tile_request(x, z, &world.world);
        let (id, payload) = self
            .exchange(MSG_TILE_REQUEST, &request)
            .map_err(FetchError::Network)?;
        if id != MSG_TILE {
            self.answer_failed = true;
            return Err(FetchError::Network(error!(
                "expected tile, got message {id}"
            )));
        }
        let tile = TileInput::parse(&payload).map_err(FetchError::Wire)?;
        if tile.x != x || tile.z != z {
            self.answer_failed = true;
            return Err(FetchError::Network(error!(
                "the server answered with tile ({},{})",
                tile.x, tile.z
            )));
        }
        let class = usize::try_from(tile.cell_class).unwrap_or(usize::MAX);
        if class >= world.cell_classes.len() {
            self.answer_failed = true;
            return Err(FetchError::Network(error!(
                "unknown cell class {}",
                tile.cell_class
            )));
        }
        Ok(tile)
    }

    /// Sends one request on the current connection (opening one if needed) and reads the answer.
    fn exchange(&mut self, id: u32, payload: &[u8]) -> io::Result<(u32, Vec<u8>)> {
        let stream = match &mut self.stream {
            Some(s) => s,
            slot => slot.insert(open(&self.host, &self.policy)?),
        };
        let target = self.host.to_string();
        write_frame(stream, id, payload).map_err(|e| with_host(&e, &target))?;
        // One deadline for the whole message (spec 3.1), not one per `read`.
        let deadline = Instant::now().checked_add(at_least_a_millisecond(self.policy.recv_timeout));
        read_frame(&mut DeadlineReader { stream, deadline }).map_err(|e| with_host(&e, &target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(length: u32, id: u32, payload: &[u8]) -> Vec<u8> {
        let mut v = length.to_le_bytes().to_vec();
        v.extend_from_slice(&id.to_le_bytes());
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn the_default_backoff_is_five_tries_in_ten_seconds() {
        let p = RetryPolicy::default();
        assert_eq!(p.attempts, 5);
        let total: Duration = (1..p.attempts).map(|n| p.delay_unit * n).sum();
        assert_eq!(total, Duration::from_secs(10));
    }

    #[test]
    fn read_frame_rules() {
        let (id, p) = read_frame(&mut Cursor::new(frame(7, 5, &[1, 2, 3]))).expect("ok");
        assert_eq!((id, p), (5, vec![1, 2, 3]));
        let (id, p) = read_frame(&mut Cursor::new(frame(4, 9, &[]))).expect("empty");
        assert_eq!((id, p), (9, vec![]));
        for bad in [0u32, 3, MAX_FRAME + 1, u32::MAX] {
            let e = read_frame(&mut Cursor::new(frame(bad, 5, &[0; 8]))).expect_err("bad");
            assert!(e.to_string().contains("invalid frame"), "{e}");
        }
    }

    #[test]
    fn read_frame_longer_than_the_stream_is_truncated_not_allocated() {
        // Announces 1 GiB, delivers 5 bytes: an error, and only 5 bytes were ever buffered.
        let e = read_frame(&mut Cursor::new(frame(MAX_FRAME, 5, &[1; 5]))).expect_err("short");
        assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn read_chunked_crosses_chunk_boundaries() {
        let data = vec![7u8; READ_CHUNK + 5];
        let out = read_chunked(&mut Cursor::new(&data), data.len()).expect("ok");
        assert_eq!(out.len(), data.len());
        assert!(read_chunked(&mut Cursor::new(&data), data.len() + 1).is_err());
    }

    #[test]
    fn lazy_client_retries_the_first_connect() {
        // Port 1: no test listens there, so every connect is refused. A port that was bound and freed can go to a
        // parallel test. With attempts 3 the client sleeps
        // `delay_unit * 1` and `delay_unit * 2` between them, a lower bound on the time taken.
        let policy = RetryPolicy {
            attempts: 3,
            delay_unit: Duration::from_millis(30),
            // Windows answers with "refused" only after about 2 s; a timeout is not retried.
            connect_timeout: Duration::from_secs(10),
            ..RetryPolicy::default()
        };
        let host = Host::parse("127.0.0.1:1").expect("host");
        let mut client = Client::lazy(&host, &policy);
        let world = WorldParams::default();
        let started = Instant::now();
        let e = client.tile(0, 0, &world).expect_err("refused");
        assert!(matches!(e, FetchError::Network(_)), "{e}");
        assert!(started.elapsed() >= Duration::from_millis(90));
    }

    #[test]
    fn write_frame_layout() {
        let mut out = Vec::new();
        write_frame(&mut out, 3, &[9, 8]).expect("ok");
        assert_eq!(out, frame(6, 3, &[9, 8]));
    }

    fn policy(attempts: u32) -> RetryPolicy {
        RetryPolicy {
            attempts,
            delay_unit: Duration::from_secs(1),
            ..RetryPolicy::default()
        }
    }

    #[test]
    fn retry_transient_succeeds_after_two_refused_tries() {
        let mut calls = 0u32;
        let mut waits = Vec::new();
        let got = retry_transient(
            &policy(5),
            || {
                calls += 1;
                if calls < 3 {
                    Err(io::Error::from(io::ErrorKind::ConnectionRefused))
                } else {
                    Ok(7u8)
                }
            },
            |d| waits.push(d),
        )
        .expect("third try works");
        assert_eq!((got, calls), (7, 3));
        assert_eq!(waits, vec![Duration::from_secs(1), Duration::from_secs(2)]);
    }

    #[test]
    fn retry_transient_gives_up_after_the_last_attempt() {
        let mut calls = 0u32;
        let mut waits = Vec::new();
        let e = retry_transient(
            &policy(3),
            || {
                calls += 1;
                Err::<(), _>(io::Error::from(io::ErrorKind::ConnectionReset))
            },
            |d| waits.push(d),
        )
        .expect_err("always reset");
        assert_eq!(calls, 3);
        // No wait after the last try.
        assert_eq!(waits, vec![Duration::from_secs(1), Duration::from_secs(2)]);
        assert_eq!(e.kind(), io::ErrorKind::ConnectionReset);
        assert!(e.to_string().contains("after 3 attempts"), "{e}");
    }

    #[test]
    fn retry_transient_does_not_retry_a_name_that_does_not_resolve() {
        let mut calls = 0u32;
        let mut waits = Vec::new();
        let e = retry_transient(
            &policy(5),
            || {
                calls += 1;
                Err::<(), _>(error!("cannot resolve dayz.invalid:36533: Name not known"))
            },
            |d| waits.push(d),
        )
        .expect_err("does not resolve");
        assert_eq!(calls, 1);
        assert_eq!(waits, []);
        // One attempt leaves the message as it was.
        assert_eq!(
            e.to_string(),
            "cannot resolve dayz.invalid:36533: Name not known"
        );
    }

    #[test]
    fn retry_transient_does_not_retry_a_timeout() {
        // A connect timeout is not a port that flaps, and five receive timeouts would wait an hour.
        let mut calls = 0u32;
        let mut waits = Vec::new();
        let e = retry_transient(
            &policy(5),
            || {
                calls += 1;
                Err::<(), _>(io::Error::from(io::ErrorKind::TimedOut))
            },
            |d| waits.push(d),
        )
        .expect_err("timed out");
        assert_eq!(calls, 1);
        assert_eq!(waits, []);
        assert_eq!(
            e.to_string(),
            io::Error::from(io::ErrorKind::TimedOut).to_string()
        );
    }
}
