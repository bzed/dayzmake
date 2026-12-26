//! The table of the files of a version and the answer to one request.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hyper::body::{Bytes, Frame, SizeHint};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};

use crate::sheet::{Manifest, is_sheet_path};

/// The most bytes of a file that are read at once.
const PART: u64 = 64 * 1024;

const HTML: &str = "text/html; charset=utf-8";
const SVG: &str = "image/svg+xml";
const TEXT: &str = "text/plain; charset=utf-8";
/// The content types that a sheet has.
const TYPES: [&str; 5] = [
    HTML,
    "text/css; charset=utf-8",
    "text/javascript; charset=utf-8",
    SVG,
    "image/webp",
];

const POLICY: &str = "default-src 'none'; img-src 'self'; style-src 'self'; script-src 'self'; \
                      base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// A plan has its own `<style>`. A page shows it by `<img>`, and a link opens it alone.
const SVG_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";

#[derive(Debug, Clone)]
struct Entry {
    folder: Arc<Path>,
    /// The `/`-separated path below the folder, which [`is_sheet_path`] accepted.
    path: String,
    size: u64,
    content_type: &'static str,
    /// The SHA-1 in quotes.
    etag: HeaderValue,
}

/// The files that the server gives for one version of a sheet: a table from the path of a URL to the file, its
/// size, content type and `ETag`.
///
/// The server gives no file that is not in the table. A version also has the files of the version before it that
/// have the hash of their content in the name (all but the pages), so that a page which a visitor loaded before
/// the change still works.
#[derive(Debug)]
#[non_exhaustive]
pub struct Version {
    files: BTreeMap<String, Entry>,
    earlier: BTreeMap<String, Entry>,
}

impl Version {
    /// The version with the files that `manifest` names below `folder`, after the version `previous`.
    ///
    /// The manifest is untrusted. An entry is left out when a sheet has no file with such a path or content type,
    /// or when its SHA-1 is not 40 hex digits. `sheet.json` and `sheet.partial` are never in the table. This
    /// reads no file.
    #[must_use]
    pub fn new(folder: &Path, manifest: &Manifest, previous: Option<&Version>) -> Self {
        let folder: Arc<Path> = Arc::from(folder);
        let mut files = BTreeMap::new();
        for (path, file) in &manifest.files {
            let content_type = TYPES.into_iter().find(|t| *t == file.content_type);
            let is_sha1 = file.sha1.len() == 40 && file.sha1.bytes().all(|b| b.is_ascii_hexdigit());
            let etag = HeaderValue::from_str(&format!("\"{}\"", file.sha1));
            if let (true, true, Some(content_type), Ok(etag)) =
                (is_sheet_path(path), is_sha1, content_type, etag)
            {
                let entry = Entry {
                    folder: Arc::clone(&folder),
                    path: path.clone(),
                    size: file.size,
                    content_type,
                    etag,
                };
                files.insert(format!("/{path}"), entry);
            }
        }
        let earlier = previous.map(|previous| {
            previous
                .files
                .iter()
                .filter(|(url, entry)| entry.content_type != HTML && !files.contains_key(*url))
                .map(|(url, entry)| (url.clone(), entry.clone()))
                .collect()
        });
        Self {
            files,
            earlier: earlier.unwrap_or_default(),
        }
    }

    /// Also gives the files of the version `older` that have the hash of their content in the name, so that a page
    /// of it still works.
    #[must_use]
    pub fn keeping(mut self, older: &Version) -> Self {
        let older = older.files.iter();
        for (url, entry) in older
            .filter(|(url, entry)| entry.content_type != HTML && !self.files.contains_key(*url))
        {
            self.earlier
                .entry(url.clone())
                .or_insert_with(|| entry.clone());
        }
        self
    }

    /// The entry of the path of a URL. The path is only compared; it never becomes a part of a file path.
    fn entry(&self, url: &str) -> Option<&Entry> {
        let url = if url == "/" { "/index.html" } else { url };
        self.files.get(url).or_else(|| self.earlier.get(url))
    }
}

/// The body of an answer.
#[derive(Debug)]
pub(super) enum Body {
    Empty,
    Text(Option<Bytes>),
    /// The `left` bytes that are still to send of a file of `size` bytes.
    File {
        file: File,
        size: u64,
        left: u64,
    },
}

impl hyper::body::Body for Body {
    type Data = Bytes;
    type Error = Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Error>>> {
        Poll::Ready(match self.get_mut() {
            Body::Empty | Body::File { left: 0, .. } => None,
            Body::Text(text) => text.take().map(|text| Ok(Frame::data(text))),
            Body::File { file, size, left } => {
                Some(read_part(file, *size, left).map(|part| Frame::data(part.into())))
            }
        })
    }

    fn is_end_stream(&self) -> bool {
        match self {
            Body::Empty => true,
            Body::Text(text) => text.is_none(),
            Body::File { left, .. } => *left == 0,
        }
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(match self {
            Body::Empty => 0,
            Body::Text(text) => text
                .as_ref()
                .map_or(0, |text| u64::try_from(text.len()).unwrap_or(u64::MAX)),
            Body::File { left, .. } => *left,
        })
    }
}

/// The next part of a file. An error closes the connection, so that a file which changed gives no whole answer.
/// The read blocks the one thread of the server, which is short for a local file.
fn read_part(file: &mut File, size: u64, left: &mut u64) -> Result<Vec<u8>, Error> {
    let changed = || Error::new(ErrorKind::InvalidData, "the file changed");
    let most = usize::try_from((*left).min(PART)).map_err(|_| changed())?;
    let mut part = vec![0; most];
    let read = file.read(&mut part)?;
    if read == 0 {
        return Err(changed());
    }
    part.truncate(read);
    *left = left.saturating_sub(u64::try_from(read).map_err(|_| changed())?);
    if *left == 0 && file.metadata()?.len() != size {
        return Err(changed());
    }
    Ok(part)
}

/// Why the server gives no file for an entry.
enum Refusal {
    /// The file is not there as the table says.
    Missing,
    /// The system did not let the server look at the file or open it; the next request can succeed.
    Unavailable,
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        if error.kind() == ErrorKind::NotFound {
            Refusal::Missing
        } else {
            Refusal::Unavailable
        }
    }
}

/// The file of an entry, when it is there as the table says: a file of this size, and neither it nor a folder
/// below the folder of the sheet is a symbolic link.
fn open(entry: &Entry) -> Result<File, Refusal> {
    let mut path = PathBuf::from(&*entry.folder);
    let mut parts = entry.path.split('/').peekable();
    let mut found = None;
    while let Some(part) = parts.next() {
        path.push(part);
        let meta = fs::symlink_metadata(&path)?;
        if parts.peek().is_some() {
            if !meta.is_dir() {
                return Err(Refusal::Missing);
            }
        } else if meta.is_file() && meta.len() == entry.size {
            found = Some(meta);
        }
    }
    let found = found.ok_or(Refusal::Missing)?;
    let file = File::open(&path)?;
    let opened = file.metadata()?;
    // the path can have changed between the check and the open
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (opened.dev(), opened.ino()) != (found.dev(), found.ino()) {
            return Err(Refusal::Missing);
        }
    }
    if opened.is_file() && opened.len() == found.len() {
        Ok(file)
    } else {
        Err(Refusal::Missing)
    }
}

/// Whether the `If-None-Match` of a request names `etag`.
fn has_etag<B>(request: &Request<B>, etag: &HeaderValue) -> bool {
    request
        .headers()
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || Some(tag.strip_prefix("W/").unwrap_or(tag)) == etag.to_str().ok())
}

/// An answer with the headers that each answer has.
fn response(status: StatusCode, content_type: &'static str, body: Body) -> Response<Body> {
    let policy = if content_type == SVG {
        SVG_POLICY
    } else {
        POLICY
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::CACHE_CONTROL, "no-cache"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn refusal(status: StatusCode, text: &'static str, head: bool) -> Response<Body> {
    let length = HeaderValue::from(text.len());
    let body = if head {
        Body::Empty
    } else {
        Body::Text(Some(Bytes::from_static(text.as_bytes())))
    };
    let mut response = response(status, TEXT, body);
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, length);
    response
}

fn found<B>(version: &Version, request: &Request<B>) -> Response<Body> {
    let head = request.method() == Method::HEAD;
    if !head && request.method() != Method::GET {
        let mut response = refusal(
            StatusCode::METHOD_NOT_ALLOWED,
            "method not allowed\n",
            false,
        );
        let allow = HeaderValue::from_static("GET, HEAD");
        response.headers_mut().insert(header::ALLOW, allow);
        return response;
    }
    let entry = version.entry(request.uri().path()).ok_or(Refusal::Missing);
    let (entry, file) = match entry.and_then(|entry| Ok((entry, open(entry)?))) {
        Ok(found) => found,
        Err(Refusal::Missing) => return refusal(StatusCode::NOT_FOUND, "not found\n", head),
        Err(Refusal::Unavailable) => {
            return refusal(StatusCode::SERVICE_UNAVAILABLE, "unavailable\n", head);
        }
    };
    let unchanged = has_etag(request, &entry.etag);
    let body = if head || unchanged {
        Body::Empty
    } else {
        Body::File {
            file,
            size: entry.size,
            left: entry.size,
        }
    };
    let status = if unchanged {
        StatusCode::NOT_MODIFIED
    } else {
        StatusCode::OK
    };
    let mut response = response(status, entry.content_type, body);
    let headers = response.headers_mut();
    headers.insert(header::ETAG, entry.etag.clone());
    if entry.content_type != HTML {
        let cache = HeaderValue::from_static("public, max-age=31536000, immutable");
        headers.insert(header::CACHE_CONTROL, cache);
    }
    if !unchanged {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(entry.size));
    }
    response
}

/// The answer to one request. It reads no body of the request; after a request with a body, the connection
/// closes.
pub(super) fn answer<B: hyper::body::Body>(
    version: &Version,
    request: &Request<B>,
) -> Response<Body> {
    let mut response = found(version, request);
    if !request.body().is_end_stream() {
        let close = HeaderValue::from_static("close");
        response.headers_mut().insert(header::CONNECTION, close);
    }
    response
}
