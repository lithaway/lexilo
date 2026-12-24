//! Local resource HTTP server.
//!
//! Dictionary entries are rendered inside a sandboxed `srcdoc` iframe. On Windows
//! WebView2 cannot route requests that originate from inside such an iframe to a
//! Tauri custom-scheme handler (see tauri#11505 — they fail with "connection
//! refused"), so assets referenced through an `mdx://` URL would not load. Serving
//! the same resources over a real loopback HTTP server gives the iframe a normal,
//! fully-resolvable URL — images, styles and JS load, and the dictionary's own
//! scripts can still derive a working resource base URL from `document.currentScript.src`
//! and dynamically load further assets.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::Cursor;
use std::sync::Arc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use crate::dict::mdict::DictManager;

const CIAO_EXACT: &str = "Access-Control-Allow-Origin";
const CIAO_METHODS: &str = "Access-Control-Allow-Methods";
const CIAO_HEADERS: &str = "Access-Control-Allow-Headers";
const CIAO_PNA: &str = "Access-Control-Allow-Private-Network";
const CONTENT_TYPE: &str = "Content-Type";
const CACHE_CONTROL: &str = "Cache-Control";
const ACCEPT_RANGES: &str = "Accept-Ranges";
const CONTENT_RANGE: &str = "Content-Range";
const HTTP_WORKERS: usize = 4;

fn cors_origin() -> Header {
    Header::from_bytes(CIAO_EXACT.as_bytes(), b"*").expect("static CORS header")
}
fn cors_methods() -> Header {
    Header::from_bytes(CIAO_METHODS.as_bytes(), b"GET, HEAD, OPTIONS")
        .expect("static CORS header")
}
fn cors_headers() -> Header {
    Header::from_bytes(CIAO_HEADERS.as_bytes(), b"Range").expect("static CORS header")
}
fn cors_pna() -> Header {
    Header::from_bytes(CIAO_PNA.as_bytes(), b"true").expect("static PNA header")
}
fn accept_ranges() -> Header {
    Header::from_bytes(ACCEPT_RANGES.as_bytes(), b"bytes").expect("static Accept-Ranges header")
}
fn cache_control() -> Header {
    Header::from_bytes(CACHE_CONTROL.as_bytes(), b"public, max-age=3600")
        .expect("static Cache-Control header")
}
fn content_type(value: &str) -> Result<Header, String> {
    Header::from_bytes(CONTENT_TYPE.as_bytes(), value.as_bytes())
        .map_err(|()| format!("invalid Content-Type header: {value}"))
}
fn content_range(value: &str) -> Result<Header, String> {
    Header::from_bytes(CONTENT_RANGE.as_bytes(), value.as_bytes())
        .map_err(|()| format!("invalid Content-Range header: {value}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParsedRange {
    /// Satisfiable inclusive byte range `[start, end]`.
    Satisfiable(usize, usize),
    /// Syntactically valid `bytes=...` range that cannot be satisfied for `total`.
    Unsatisfiable,
}

fn parse_byte_range(header: &str, total: usize) -> Option<ParsedRange> {
    let spec = header.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        // Multi-range requests are ignored (fall back to full 200).
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if total == 0 {
        return Some(ParsedRange::Unsatisfiable);
    }
    if start_s.is_empty() {
        let suffix: usize = end_s.parse().ok()?;
        if suffix == 0 {
            return Some(ParsedRange::Unsatisfiable);
        }
        let start = total.saturating_sub(suffix);
        return Some(ParsedRange::Satisfiable(start, total - 1));
    }
    let start: usize = start_s.parse().ok()?;
    if start >= total {
        return Some(ParsedRange::Unsatisfiable);
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        let parsed: usize = end_s.parse().ok()?;
        if parsed < start {
            return Some(ParsedRange::Unsatisfiable);
        }
        parsed.min(total - 1)
    };
    Some(ParsedRange::Satisfiable(start, end))
}

/// Mint a per-session 128-bit hex token to scope the loopback HTTP server URL.
fn generate_session_token() -> String {
    #[cfg(unix)]
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let mut buf = [0u8; 16];
        if f.read_exact(&mut buf).is_ok() {
            return buf.iter().map(|b| format!("{b:02x}")).collect();
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut h1 = RandomState::new().build_hasher();
    h1.write_u128(nanos);
    h1.write_u32(pid);
    let mut h2 = RandomState::new().build_hasher();
    h2.write_u64(h1.finish());
    h2.write_u128(nanos.rotate_left(37));
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

/// Bound loopback HTTP server waiting to be spawned with a `DictManager`.
pub struct BoundResourceServer {
    server: Arc<Server>,
    service_prefix: Arc<str>,
    base_url: String,
}

impl BoundResourceServer {
    pub fn bind() -> Result<Self, String> {
        let server = Arc::new(
            Server::http("127.0.0.1:0").map_err(|e| format!("start resource server: {e}"))?,
        );
        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .ok_or("resource server bound to a non-IP address")?;

        let token = generate_session_token();
        let service_prefix: Arc<str> = Arc::from(format!("/{token}/service/"));
        let base_url = format!("http://127.0.0.1:{port}{service_prefix}");

        Ok(Self {
            server,
            service_prefix,
            base_url,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Spawn the bounded worker pool backed directly by `Arc<DictManager>`.
    pub fn spawn(self, manager: Arc<DictManager>) {
        for _ in 0..HTTP_WORKERS {
            let server = Arc::clone(&self.server);
            let manager = Arc::clone(&manager);
            let prefix = Arc::clone(&self.service_prefix);
            thread::spawn(move || serve_loop(&server, &manager, &prefix));
        }
    }
}

fn serve_loop(server: &Server, manager: &DictManager, service_prefix: &str) {
    while let Ok(request) = server.recv() {
        if let Err(e) = handle_request(request, manager, service_prefix) {
            eprintln!("[http] serve request failed: {e}");
        }
    }
}

fn handle_request(
    request: Request,
    manager: &DictManager,
    service_prefix: &str,
) -> Result<(), String> {
    let method = request.method().clone();

    if method == Method::Options {
        return request
            .respond(
                Response::empty(StatusCode(204))
                    .with_header(cors_origin())
                    .with_header(cors_methods())
                    .with_header(cors_headers())
                    .with_header(cors_pna()),
            )
            .map_err(|e| e.to_string());
    }
    if method != Method::Get && method != Method::Head {
        let mut r = Response::empty(StatusCode(405))
            .with_header(cors_origin())
            .with_header(cors_pna());
        r.add_header(content_type("text/plain")?);
        return request.respond(r).map_err(|e| e.to_string());
    }

    let range_header = (method == Method::Get).then(|| {
        request
            .headers()
            .iter()
            .find(|h| h.field.equiv("Range"))
            .map(|h| h.value.as_str().to_string())
    }).flatten();

    let response = build_response(
        request.url(),
        manager,
        service_prefix,
        method == Method::Head,
        range_header.as_deref(),
    )?;
    request.respond(response).map_err(|e| e.to_string())
}

fn build_response(
    url: &str,
    manager: &DictManager,
    service_prefix: &str,
    is_head: bool,
    range_header: Option<&str>,
) -> Result<Response<Cursor<Vec<u8>>>, String> {
    let (path, query) = match url.split_once('?') {
        Some((p, q)) => (p, q),
        None => (url, ""),
    };

    let (status, body, mime) = if path.starts_with(service_prefix) {
        let params: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        let id = params.get("dict").cloned();
        let key = params.get("key").cloned();
        match (id, key) {
            (Some(id), Some(key)) => match manager.resource(&id, &key) {
                Some(res) => {
                    let mime = if res.mime.is_empty() {
                        "application/octet-stream".to_string()
                    } else {
                        res.mime
                    };
                    (200u16, res.data, mime)
                }
                None => (404u16, Vec::new(), "text/plain".to_string()),
            },
            _ => (404u16, Vec::new(), "text/plain".to_string()),
        }
    } else {
        (404u16, Vec::new(), "text/plain".to_string())
    };

    if status == 200 && !is_head && let Some(raw_range) = range_header {
        let total = body.len();
        match parse_byte_range(raw_range, total) {
            Some(ParsedRange::Satisfiable(start, end)) => {
                let slice = body[start..=end].to_vec();
                let mut r = Response::from_data(slice).with_status_code(StatusCode(206));
                r.add_header(cors_origin());
                r.add_header(cors_pna());
                r.add_header(accept_ranges());
                r.add_header(cache_control());
                r.add_header(content_type(&mime)?);
                r.add_header(content_range(&format!("bytes {start}-{end}/{total}"))?);
                return Ok(r);
            }
            Some(ParsedRange::Unsatisfiable) => {
                let mut r = Response::from_data(Vec::new()).with_status_code(StatusCode(416));
                r.add_header(cors_origin());
                r.add_header(cors_pna());
                r.add_header(accept_ranges());
                r.add_header(content_type("text/plain")?);
                r.add_header(content_range(&format!("bytes */{total}"))?);
                return Ok(r);
            }
            None => {}
        }
    }

    let len = body.len();
    let mut r = if is_head {
        Response::from_data(Vec::new())
            .with_status_code(StatusCode(status))
            .with_header(
                Header::from_bytes(b"Content-Length", len.to_string().as_bytes())
                    .map_err(|()| "invalid Content-Length header".to_string())?,
            )
    } else {
        Response::from_data(body).with_status_code(StatusCode(status))
    };
    r.add_header(cors_origin());
    r.add_header(cors_pna());
    r.add_header(content_type(&mime)?);
    if status == 200 {
        r.add_header(accept_ranges());
        r.add_header(cache_control());
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::{ParsedRange, parse_byte_range};

    #[test]
    fn parse_byte_range_handles_standard_suffix_and_unsatisfiable() {
        assert_eq!(parse_byte_range("bytes=0-3", 10), Some(ParsedRange::Satisfiable(0, 3)));
        assert_eq!(parse_byte_range("bytes=4-", 10), Some(ParsedRange::Satisfiable(4, 9)));
        assert_eq!(parse_byte_range("bytes=-3", 10), Some(ParsedRange::Satisfiable(7, 9)));
        assert_eq!(parse_byte_range("bytes=0-99", 10), Some(ParsedRange::Satisfiable(0, 9)));
        assert_eq!(parse_byte_range("bytes=10-12", 10), Some(ParsedRange::Unsatisfiable));
        assert_eq!(parse_byte_range("bytes=5-2", 10), Some(ParsedRange::Unsatisfiable));
        assert_eq!(parse_byte_range("bytes=-0", 10), Some(ParsedRange::Unsatisfiable));
        assert_eq!(parse_byte_range("bytes=0-1", 0), Some(ParsedRange::Unsatisfiable));
        assert_eq!(parse_byte_range("bytes=0-1,2-3", 10), None);
        assert_eq!(parse_byte_range("items=0-3", 10), None);
    }
}
