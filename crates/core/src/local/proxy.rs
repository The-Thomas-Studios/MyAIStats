//! The recording proxy: a small HTTP server on 127.0.0.1 that forwards each request unchanged to
//! the model server and streams the answer back while a [`Meter`] reads its numbers.

use std::io::{Read, Write};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::{request_model, Endpoint, Meter, Record, Sink};

/// Largest request body forwarded (images in a prompt can be large).
const MAX_REQUEST: u64 = 512 << 20;

/// Hop-by-hop headers (and the ones the proxy sets itself) that are not forwarded.
const SKIP: &[&str] = &[
    "host",
    "connection",
    "keep-alive",
    "proxy-connection",
    "transfer-encoding",
    "content-length",
    "te",
    "trailer",
    "upgrade",
    "accept-encoding",
    "expect",
];

pub struct Proxy {
    server: Arc<tiny_http::Server>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy").finish_non_exhaustive()
    }
}

impl Proxy {
    /// Listen on 127.0.0.1:`port` and forward to `upstream`.
    pub fn start(ep: Endpoint, sink: Arc<Sink>) -> Result<Self> {
        anyhow::ensure!(ep.port != 0, "no port set");
        let url = reqwest::Url::parse(&ep.upstream).context("model server address")?;
        anyhow::ensure!(
            matches!(url.scheme(), "http" | "https"),
            "model server address must start with http:// or https://"
        );
        let server = tiny_http::Server::http(("127.0.0.1", ep.port))
            .map_err(|e| anyhow::anyhow!("127.0.0.1:{}: {e}", ep.port))?;
        let server = Arc::new(server);
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .timeout(None)
            .build()?;
        let s = server.clone();
        let thread = std::thread::Builder::new()
            .name(format!("{}-proxy", ep.source))
            .spawn(move || {
                for req in s.incoming_requests() {
                    let (ep, sink, client) = (ep.clone(), sink.clone(), client.clone());
                    let _ = std::thread::Builder::new()
                        .name(format!("{}-request", ep.source))
                        .spawn(move || handle(req, &ep, &sink, &client));
                }
            })?;
        Ok(Self {
            server,
            thread: Some(thread),
        })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn handle(
    mut req: tiny_http::Request,
    ep: &Endpoint,
    sink: &Sink,
    client: &reqwest::blocking::Client,
) {
    let method = req.method().as_str().to_string();
    let url = format!("{}{}", ep.upstream, req.url());
    let mut body = Vec::new();
    if req
        .as_reader()
        .take(MAX_REQUEST)
        .read_to_end(&mut body)
        .is_err()
    {
        let _ = req.respond(tiny_http::Response::empty(400));
        return;
    }
    let Ok(m) = reqwest::Method::from_bytes(method.as_bytes()) else {
        let _ = req.respond(tiny_http::Response::empty(405));
        return;
    };
    let mut up = client.request(m, &url);
    for h in req.headers() {
        let name = h.field.as_str().as_str();
        if !SKIP.iter().any(|s| name.eq_ignore_ascii_case(s)) {
            up = up.header(name, h.value.as_str());
        }
    }
    let req_model = request_model(&body);
    let started = Instant::now();
    let ts = chrono::Utc::now().timestamp_millis();
    let resp = match up.body(body).send() {
        Ok(r) => r,
        Err(e) => {
            sink.failed(ep.source);
            tracing::debug!("{} proxy: {e}", ep.source);
            let msg = format!(
                "MyAIStats could not reach the model server at {}\n",
                ep.upstream
            );
            let _ = req.respond(tiny_http::Response::from_string(msg).with_status_code(502));
            return;
        }
    };
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let mut head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (k, v) in resp.headers() {
        let name = k.as_str();
        if SKIP.contains(&name) {
            continue;
        }
        if let Ok(v) = v.to_str() {
            head.push_str(&format!("{name}: {v}\r\n"));
        }
    }
    let no_body = method == "HEAD" || status == 204 || status == 304;
    if !no_body {
        head.push_str("Transfer-Encoding: chunked\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut out = req.into_writer();
    if out
        .write_all(head.as_bytes())
        .and_then(|_| out.flush())
        .is_err()
    {
        return;
    }
    if no_body {
        return;
    }
    let mut meter = (status < 400).then(|| Meter::new(&content_type));
    let mut first = None;
    let mut resp = resp;
    let mut buf = vec![0u8; 16 << 10];
    let mut client_gone = false;
    loop {
        let n = match resp.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        if first.is_none() {
            first = Some(started.elapsed().as_millis() as i64);
        }
        if let Some(m) = &mut meter {
            m.feed(&buf[..n]);
        }
        if !client_gone {
            let w = write!(out, "{n:x}\r\n")
                .and_then(|_| out.write_all(&buf[..n]))
                .and_then(|_| out.write_all(b"\r\n"))
                .and_then(|_| out.flush());
            client_gone = w.is_err();
        }
    }
    let last = started.elapsed().as_millis() as i64;
    if !client_gone {
        let _ = out.write_all(b"0\r\n\r\n").and_then(|_| out.flush());
    }
    let Some(measured) = meter.and_then(Meter::finish) else {
        return;
    };
    let Some(model) = measured.model.or(req_model) else {
        return;
    };
    sink.push(Record {
        source: ep.source,
        model,
        ts,
        tokens: measured.tokens,
        estimated: measured.estimated,
        first_ms: first.unwrap_or(last),
        last_ms: last,
    });
}
