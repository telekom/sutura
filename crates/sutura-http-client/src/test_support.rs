//! A real local HTTP server - "ports get fakes, not mocked HTTP".
//!
//! `pub` behind this crate's `test` feature so a reader's own tests AND a composition root's
//! served-binary suite can build the same fake rather than each crate carrying a second copy.
//!
//! **Moved here (issue #970's review) from `sutura-catalog-datahub::test_support`**, which issue
//! #202's second PR had already made `pub` behind that crate's own `http` feature for the identical
//! reason: `sutura-cli`'s served suite needs a real loopback server to boot a composed deployment
//! against, and an integration test binary cannot see another crate's `tests/` directory at all -
//! Rust exposes no such thing, only the library does. Once `sutura-catalog-openmetadata` needed the
//! SAME fake, the two copies were byte-for-byte identical wire plumbing (`cargo xtask check-jscpd`
//! measured it), which is what moved it one crate further out rather than leaving a second copy.
//!
//! **`#[cfg(feature = "test")]`, not `#[cfg(test)]`.** A downstream crate's OWN test
//! compilation is what needs to see this, and `#[cfg(test)]` on an item never crosses a dependency
//! edge. A catalog crate folds `sutura-http-client/test` into its own `http` feature, so
//! this module compiles into any NON-test `--features http` build too (`sutura-cli --features
//! datahub`, in particular) - dead code there, never called by production composition, but real
//! object code in a shipped binary. **Stated rather than hidden**, the same trade
//! `.agents/skills/sutura/crate-map/SKILL.md`'s "why a networked adapter hides behind a default-off
//! feature" already accepted for `sutura-catalog-datahub::test_support`: `std::net::TcpListener`
//! adds no new DEPENDENCY edge to the four cross builds' `crane.buildDepsOnly` derivation, which is
//! what that argument is about.

#![expect(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test: a fake server shared by both catalog HTTP readers' own tests and \
              sutura-cli's served-binary suite. The module is NOT #[cfg(test)] - integration tests \
              build the library with cfg(test)=false, so it must compile like production code - but \
              its panics and slices are how a test asserts invariants, so the production-code \
              restriction lints it triggers are scoped out here and nowhere else."
)]

use std::io::Write as _;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

/// How long [`FakeServer::finish`] waits for every scripted answer to be taken.
///
/// Counted from the `finish` call, not from `start`: a caller that calls `finish` once its code
/// under test has returned waits only for the server thread's last write.
const FINISH_TIMEOUT: Duration = Duration::from_secs(10);

/// One scripted answer: a status, a body, and how long to wait before sending it.
pub struct Scripted {
    status: u16,
    body: Vec<u8>,
    delay: Duration,
    header: Option<(&'static str, &'static str)>,
}

impl Scripted {
    #[must_use]
    pub fn ok(body: &serde_json::Value) -> Self {
        Self {
            status: 200,
            body: body.to_string().into_bytes(),
            delay: Duration::ZERO,
            header: None,
        }
    }

    #[must_use]
    pub fn status(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.as_bytes().to_vec(),
            delay: Duration::ZERO,
            header: None,
        }
    }

    #[must_use]
    pub fn delayed(body: &serde_json::Value, delay: Duration) -> Self {
        Self {
            status: 200,
            body: body.to_string().into_bytes(),
            delay,
            header: None,
        }
    }

    #[must_use]
    pub const fn with_header(mut self, name: &'static str, value: &'static str) -> Self {
        self.header = Some((name, value));
        self
    }

    /// The status this scripted answer is served with - public so a TLS loopback variant of the
    /// fake ([`crate::tls_test_support`]) can serve the SAME answers this server does, instead of a
    /// second worth of page-building. Named `status_code` rather than `status` because
    /// [`Self::status`] is already the constructor's name.
    #[must_use]
    pub const fn status_code(&self) -> u16 {
        self.status
    }

    /// The body this scripted answer is served with - see [`Self::status_code`] for why it is public.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// A response whose body is opaque bytes, as a size-cap test needs: a body that must be too big
    /// to be legal JSON (the length check runs before decode), so it is not served through the
    /// JSON-typed constructors above.
    #[must_use]
    pub const fn raw(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            body,
            delay: Duration::ZERO,
            header: None,
        }
    }
}

/// One request this fake server answered: its request line, its `authorization` header, and its
/// body.
///
/// The request LINE (`METHOD /path?query HTTP/1.1`) is the one thing that proves what a reader
/// actually dialled - `?fields=`, `?limit=`, the exact path - and not only that it dialled
/// SOMETHING.
///
/// **Why the request line and not only the header.** Issue #970's round-2 review measured that a
/// suite asserting on `authorization` alone cannot see a query-parameter regression: deleting
/// `http.rs`'s own `fields_param` construction left every existing test green, because none of
/// them read the URL a request carried. This type is the fix - a test that wants to prove a query
/// parameter reached the wire reads [`Self::request_line`], not a bearer header that says nothing
/// about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedRequest {
    request_line: String,
    authorization: Option<String>,
    body: String,
}

impl CapturedRequest {
    /// The request line, verbatim off the wire (`GET /api/v1/tables?limit=1000 HTTP/1.1`) - no
    /// trailing `\r\n`.
    #[must_use]
    pub fn request_line(&self) -> &str {
        &self.request_line
    }

    /// The `authorization` header's value, if the request carried one.
    #[must_use]
    pub fn authorization(&self) -> Option<&str> {
        self.authorization.as_deref()
    }

    /// The request body, read to its `Content-Length`; empty when none was sent.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }
}

/// Every request this fake server has answered, in order.
pub type CapturedAuthorizations = Vec<CapturedRequest>;

/// A real local HTTP/1.1 server answering one [`Scripted`] response per connection, in order, then
/// closing.
///
/// Captures each request's line, `authorization` header, and body so a test can assert both the
/// exact URL dialled and that the bearer and payload were sent.
pub struct FakeServer {
    addr: SocketAddr,
    answered: Receiver<CapturedAuthorizations>,
}

impl FakeServer {
    pub fn start(answers: Vec<Scripted>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
        let addr = listener.local_addr().expect("a bound listener has a local address");
        // **`answers.into_iter()` bounds the loop, not `listener.incoming()`**: looping over
        // `answers` and calling `accept()` exactly that many times is what lets this thread exit
        // once the last scripted answer has been served, with no further accept ever attempted.
        let (sent, answered) = channel();
        drop(thread::spawn(move || {
            let mut requests = Vec::new();
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept() else { break };
                requests.push(read_request(&mut stream));
                if !answer.delay.is_zero() {
                    thread::sleep(answer.delay);
                }
                write_response(&mut stream, &answer);
            }
            drop(listener);
            drop(sent.send(requests));
        }));
        Self { addr, answered }
    }

    #[must_use]
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The bound loopback address, for a case that builds its own (malformed) endpoint string
    /// around it rather than using [`Self::endpoint`] as-is.
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Every request the server answered, in order, once every scripted answer is taken.
    ///
    /// Only called by a test that knows exactly how many connections it will make - a test that
    /// deliberately stops short drops the server instead, and the abandoned thread exits with the
    /// process. Bounded by `FINISH_TIMEOUT`, so code under test that never dials fails the cell
    /// instead of hanging it in `accept()`.
    pub fn finish(self) -> CapturedAuthorizations {
        match self.answered.recv_timeout(FINISH_TIMEOUT) {
            Ok(requests) => requests,
            Err(RecvTimeoutError::Timeout) => {
                panic!("the fake server must be dialled once per scripted answer: Timeout after {FINISH_TIMEOUT:?}")
            }
            Err(RecvTimeoutError::Disconnected) => {
                panic!("the fake server thread panicked before every scripted answer was taken")
            }
        }
    }
}

/// Reads one HTTP request and returns its request line, `authorization` header, and body. A GET
/// has no body, so an absent `Content-Length` reads none.
pub(crate) fn read_request(stream: &mut impl std::io::Read) -> CapturedRequest {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    while let Ok(read) = stream.read(&mut chunk) {
        if read == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..read]);
        if buf.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    let header_end = buf
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map_or(buf.len(), |pos| pos + 4);
    let text = String::from_utf8_lossy(&buf[..header_end]);
    let request_line = text.lines().next().unwrap_or_default().to_owned();
    let authorization = text
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
        .map(|line| line.split_once(':').map_or("", |(_, value)| value).trim().to_owned());
    let content_length = text
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|line| line.split_once(':').map(|(_, value)| value.trim()))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body_bytes = buf[header_end..].to_vec();
    while body_bytes.len() < content_length {
        match stream.read(&mut chunk) {
            Ok(read) if read > 0 => body_bytes.extend_from_slice(&chunk[..read]),
            _ => break,
        }
    }
    let body = String::from_utf8_lossy(&body_bytes[..body_bytes.len().min(content_length)]).into_owned();
    CapturedRequest {
        request_line,
        authorization,
        body,
    }
}

fn write_response(stream: &mut TcpStream, answer: &Scripted) {
    let status = answer.status;
    let body = &answer.body;
    let head = format!(
        "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    drop(stream.write_all(head.as_bytes()));
    if let Some((name, value)) = answer.header {
        drop(write!(stream, "{name}: {value}\r\n"));
    }
    drop(stream.write_all(b"\r\n"));
    drop(stream.write_all(body));
    drop(stream.flush());
}
