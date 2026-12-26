//! The read-only HTTP server of a finished sheet, which can face the internet.
//!
//! [`serve`] answers `GET` and `HEAD` for the files of the current [`Version`], a table that is in memory. No part
//! of a request becomes a part of a file path, a header, a body or a message; the query and the `Host` of a
//! request are ignored. All other paths are 404 and all other methods are 405. A file is opened when it is
//! requested. A file that is missing, is a symbolic link or has another size than the table says is 404. A file
//! that cannot be opened for another reason, such as no free file descriptor, is 503. The server writes nothing,
//! reads no body of a request and has no TLS: put a reverse proxy in front of it for that.
//!
//! [`Limits`] bound the number of connections, the size of the head of a request, the time for it and the time
//! without progress. A connection over the limit of connections is closed at once. While the server waits for a
//! client to take an answer, the client must also take 1 KiB for each second after [`Limits::idle_time`].
//!
//! A slow client can lose a large answer, also when it reads all the time. The server does not see each byte that
//! the client takes: the system says that it takes more bytes only when a large part of its send buffer is free.
//! On Linux, with the default limits, clients that read 20 kB per second lost an answer of 16 MiB. A reverse proxy
//! in front of the server takes the answers fast and avoids this.
//!
//! The server answers a head that it cannot read with a bare status line (400, 414 or 431) without the headers of
//! its other answers, and without a body. The HTTP library makes these answers.

mod answer;

use std::convert::Infallible;
use std::io::{Error, IoSlice};
use std::net::TcpListener;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::thread::JoinHandle;
use std::time::Duration;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::{Instant, Sleep};

pub use answer::Version;

/// The smallest and the largest head limit; the HTTP library takes no smaller one.
const HEAD: std::ops::RangeInclusive<usize> = 8 * 1024..=1024 * 1024;
/// The longest time of a limit, so that no time overflows.
const LONGEST: Duration = Duration::from_hours(24);
/// The bytes per second that a client must take, as far as the system shows it, when the server waits for it.
const SLOWEST: u64 = 1024;
/// The pause after an error of `accept`, such as no free file descriptor, so that the server does not spin.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// The limits of [`serve`]. Start with [`Limits::default`] and change the fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The most connections at once; 128 by default.
    pub connections: usize,
    /// The most bytes of the head of a request; 16 KiB by default. A value below 8 KiB counts as 8 KiB and one
    /// above 1 MiB as 1 MiB.
    pub head: usize,
    /// The most time for the head of a request, also the time that a connection waits for its next request; 10 s
    /// by default.
    pub head_time: Duration,
    /// The most time without a byte from or to the client; 30 s by default.
    pub idle_time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 128,
            head: 16 * 1024,
            head_time: Duration::from_secs(10),
            idle_time: Duration::from_secs(30),
        }
    }
}

/// A server that runs on its own thread. Drop stops it and closes its listener and its connections.
#[derive(Debug)]
#[non_exhaustive]
pub struct Server {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        // the thread waits for the end of this channel
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            // a panic of the thread was printed when it happened
            let _ = thread.join();
        }
    }
}

/// Serves the version that `current` has at the time of each request, on `listener`, from a new thread. The
/// caller puts a new [`Version`] into `current` to publish it; answers that run keep their files.
///
/// # Errors
///
/// The listener cannot be used, or the thread cannot be started.
pub fn serve(
    listener: TcpListener,
    current: Arc<Mutex<Arc<Version>>>,
    limits: Limits,
) -> Result<Server, Error> {
    listener.set_nonblocking(true)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    let listener = {
        let _inside = runtime.enter();
        tokio::net::TcpListener::from_std(listener)?
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let thread = std::thread::Builder::new()
        .name("serve".to_string())
        .spawn(move || {
            runtime.spawn(accept(listener, current, limits, ACCEPT_PAUSE));
            // an error says that the sender is gone, which is the signal to stop
            let _ = runtime.block_on(stopped);
            // the drop of the runtime drops the listener and all connections
        })?;
    Ok(Server {
        stop: Some(stop),
        thread: Some(thread),
    })
}

/// Where the server gets its connections: its listener, or a test.
trait Connections: Send + 'static {
    fn next(&mut self) -> impl Future<Output = Result<TcpStream, Error>> + Send;
}

impl Connections for tokio::net::TcpListener {
    async fn next(&mut self) -> Result<TcpStream, Error> {
        self.accept().await.map(|(stream, _)| stream)
    }
}

/// Gives each connection its task. After an error it waits for `pause` and goes on.
async fn accept(
    mut connections: impl Connections,
    current: Arc<Mutex<Arc<Version>>>,
    limits: Limits,
    pause: Duration,
) {
    let places = Arc::new(Semaphore::new(
        limits.connections.min(Semaphore::MAX_PERMITS),
    ));
    loop {
        match connections.next().await {
            Ok(stream) => {
                // without a free place, the drop of the stream closes the connection
                if let Ok(place) = Arc::clone(&places).try_acquire_owned() {
                    tokio::spawn(connection(stream, Arc::clone(&current), limits, place));
                }
            }
            Err(_) => tokio::time::sleep(pause).await,
        }
    }
}

async fn connection(
    stream: TcpStream,
    current: Arc<Mutex<Arc<Version>>>,
    limits: Limits,
    _place: OwnedSemaphorePermit,
) {
    let stream = Timed::new(stream, limits.idle_time.min(LONGEST));
    let service = service_fn(move |request| {
        let version = Arc::clone(&current.lock().unwrap_or_else(PoisonError::into_inner));
        std::future::ready(Ok::<_, Infallible>(answer::answer(&version, &request)))
    });
    let served = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.head_time.min(LONGEST))
        .max_buf_size(limits.head.clamp(*HEAD.start(), *HEAD.end()))
        .serve_connection(TokioIo::new(stream), service)
        .await;
    // an error is one of this client; there is nobody to tell, and the server goes on
    drop(served);
}

/// The time at which a connection ends: `idle` after the last byte. While the server waits for the client to take
/// an answer (`blocked`: since when, and the bytes taken since then), it also ends when the client is slower than
/// [`SLOWEST`] after `idle`.
fn deadline(last: Instant, blocked: Option<(Instant, u64)>, idle: Duration) -> Instant {
    let quiet = last + idle;
    blocked.map_or(quiet, |(since, taken)| {
        let earned = Duration::from_millis(taken.saturating_mul(1000) / SLOWEST);
        quiet.min(since + idle + earned.min(LONGEST))
    })
}

/// A stream that gives an error when its client makes no progress, so that no client holds a place for ever.
struct Timed {
    stream: TcpStream,
    idle: Duration,
    timer: Pin<Box<Sleep>>,
    last: Instant,
    blocked: Option<(Instant, u64)>,
}

impl Timed {
    fn new(stream: TcpStream, idle: Duration) -> Self {
        Self {
            stream,
            idle,
            timer: Box::pin(tokio::time::sleep(idle)),
            last: Instant::now(),
            blocked: None,
        }
    }

    /// The error when the time of the connection is over, else pending until then.
    fn expired<T>(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, Error>> {
        let at = deadline(self.last, self.blocked, self.idle);
        self.timer.as_mut().reset(at);
        Future::poll(self.timer.as_mut(), cx).map(|()| Err(std::io::ErrorKind::TimedOut.into()))
    }

    fn written(
        &mut self,
        cx: &mut Context<'_>,
        result: Poll<Result<usize, Error>>,
    ) -> Poll<Result<usize, Error>> {
        match result {
            Poll::Ready(Ok(n)) => {
                self.last = Instant::now();
                if let Some((_, taken)) = &mut self.blocked {
                    *taken = taken.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
                }
                Poll::Ready(Ok(n))
            }
            Poll::Ready(error) => Poll::Ready(error),
            Poll::Pending => {
                self.blocked.get_or_insert((Instant::now(), 0));
                self.expired(cx)
            }
        }
    }
}

impl AsyncRead for Timed {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<Result<(), Error>> {
        let timed = self.get_mut();
        match Pin::new(&mut timed.stream).poll_read(cx, buffer) {
            Poll::Ready(result) => {
                timed.last = Instant::now();
                Poll::Ready(result)
            }
            Poll::Pending => timed.expired(cx),
        }
    }
}

impl AsyncWrite for Timed {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<Result<usize, Error>> {
        let timed = self.get_mut();
        let result = Pin::new(&mut timed.stream).poll_write(cx, bytes);
        timed.written(cx, result)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        slices: &[IoSlice<'_>],
    ) -> Poll<Result<usize, Error>> {
        let timed = self.get_mut();
        let result = Pin::new(&mut timed.stream).poll_write_vectored(cx, slices);
        timed.written(cx, result)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    /// The HTTP library flushes when it has given all bytes that it holds, so the wait for the client is over.
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        let timed = self.get_mut();
        timed.blocked = None;
        Pin::new(&mut timed.stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Error>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use super::*;

    /// Gives some errors, then the connections of its listener.
    struct Failing {
        errors: u32,
        listener: tokio::net::TcpListener,
    }

    impl Connections for Failing {
        async fn next(&mut self) -> Result<TcpStream, Error> {
            if self.errors > 0 {
                self.errors -= 1;
                return Err(Error::other("no free file descriptor"));
            }
            self.listener.next().await
        }
    }

    #[test]
    fn an_error_of_accept_does_not_stop_the_server_and_does_not_spin() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let listener = {
            let _inside = runtime.enter();
            tokio::net::TcpListener::from_std(listener).unwrap()
        };
        let version = Version::new(
            std::path::Path::new(""),
            &crate::sheet::Manifest::default(),
            None,
        );
        let current = Arc::new(Mutex::new(Arc::new(version)));
        let connections = Failing {
            errors: 3,
            listener,
        };
        let pause = Duration::from_millis(20);
        let (done, wait) = oneshot::channel();
        let started = std::time::Instant::now();
        runtime.spawn(accept(connections, current, Limits::default(), pause));
        let client = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            let limit = Some(Duration::from_secs(20));
            stream.set_read_timeout(limit).unwrap();
            stream
                .write_all(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n")
                .unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            // the runtime waits for this; it is gone only when the test failed already
            let _ = done.send(());
            answer
        });
        // an error says that the client failed, which the join shows
        let _ = runtime.block_on(wait);
        let answer = client.join().unwrap();
        assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
        // a lower bound only, so a slow machine cannot fail it
        assert!(started.elapsed() >= pause * 3);
    }

    #[test]
    fn a_client_must_take_an_answer_at_a_least_rate() {
        let start = Instant::now();
        let idle = Duration::from_secs(30);
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(deadline(at(5), None, idle), at(35));
        // a byte now and then moves the quiet time, but not the time that the bytes taken have earned
        assert_eq!(
            deadline(at(100), Some((start, 10)), idle),
            at(30) + Duration::from_millis(9)
        );
        // a client that is fast enough has the quiet time only
        assert_eq!(deadline(at(100), Some((start, 1024 * 1000)), idle), at(130));
        assert_eq!(deadline(start, Some((start, u64::MAX)), idle), at(30));
    }
}
