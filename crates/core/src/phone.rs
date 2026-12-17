//! Phone view: an opt-in, read-only page for a phone on the same local network.
//!
//! When turned on, a small HTTP server listens on the computer's local network (port 47321 by
//! default). It answers only devices with a private (LAN) address, and only after pairing: the
//! desktop app shows a QR code with a one-time link that expires after a few minutes; opening it
//! gives the phone a device key in a cookie. The page then shows a summary of usage, limits,
//! tools, models, projects and recent sessions. Nothing can be changed from the phone, incognito
//! applies to everything it shows, and "Disconnect all devices" forgets every device key at once.
//! Keys live in memory only (as hashes), so quitting the app disconnects every device too.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;

use anyhow::{anyhow, Result};
use serde::Serialize;
use ts_rs::TS;

use crate::api::Core;

/// Device keys stay valid this long after pairing (until "disconnect all" or quitting the app).
pub const DEVICE_TTL_MS: i64 = 30 * 86_400_000;
pub const MAX_DEVICES: usize = 16;
const MAX_PENDING: usize = 4;
const COOKIE: &str = "myaistats_device";
const PAGE: &str = include_str!("phone/page.html");

/// A private, link-local or loopback address: the only peers the server answers.
pub fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => lan_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return lan_v4(v4);
            }
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        }
    }
}

fn lan_v4(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

/// The computer's address on the local network, as the operating system would route outward.
/// `connect` on a UDP socket only picks a route; no packet is sent.
pub fn lan_address() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if lan_v4(v4) && !v4.is_loopback() => Some(v4),
        _ => None,
    }
}

fn random_token() -> Result<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|e| anyhow!("random: {e}"))?;
    Ok(base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        b,
    ))
}

fn token_hash(token: &str) -> String {
    use sha2::Digest;
    let d = sha2::Sha256::digest(token.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A paired phone (what the desktop lists).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Device {
    /// `iPhone`, `Android`, `iPad`… from the browser's user agent.
    pub kind: String,
    pub paired_at: i64,
    pub last_seen: i64,
    #[serde(skip)]
    #[ts(skip)]
    key_hash: String,
}

/// One-time links and paired devices (in memory only).
#[derive(Debug, Default)]
pub struct Pairing {
    /// (hash of the one-time token, expires at)
    pending: Vec<(String, i64)>,
    devices: Vec<Device>,
}

impl Pairing {
    /// A new one-time token valid for `minutes`.
    pub fn new_link(&mut self, now: i64, minutes: u32) -> Result<(String, i64)> {
        let token = random_token()?;
        let expires = now + i64::from(minutes.clamp(1, 24 * 60)) * 60_000;
        self.pending.retain(|(_, e)| *e > now);
        if self.pending.len() >= MAX_PENDING {
            self.pending.remove(0);
        }
        self.pending.push((token_hash(&token), expires));
        Ok((token, expires))
    }

    /// Use a one-time token: on success it is gone and a device key is returned.
    pub fn pair(&mut self, token: &str, now: i64, kind: &str) -> Option<String> {
        let h = token_hash(token);
        let i = self.pending.iter().position(|(p, e)| *p == h && *e > now)?;
        self.pending.remove(i);
        let key = random_token().ok()?;
        self.devices.retain(|d| now - d.paired_at < DEVICE_TTL_MS);
        if self.devices.len() >= MAX_DEVICES {
            self.devices.remove(0);
        }
        self.devices.push(Device {
            kind: kind.to_string(),
            paired_at: now,
            last_seen: now,
            key_hash: token_hash(&key),
        });
        Some(key)
    }

    /// Whether a device key is valid (and note that the device was seen).
    pub fn check(&mut self, key: &str, now: i64) -> bool {
        let h = token_hash(key);
        match self
            .devices
            .iter_mut()
            .find(|d| d.key_hash == h && now - d.paired_at < DEVICE_TTL_MS)
        {
            Some(d) => {
                d.last_seen = now;
                true
            }
            None => false,
        }
    }

    /// Forget every device and every open link.
    pub fn clear(&mut self) {
        self.pending.clear();
        self.devices.clear();
    }

    pub fn devices(&self, now: i64) -> Vec<Device> {
        self.devices
            .iter()
            .filter(|d| now - d.paired_at < DEVICE_TTL_MS)
            .cloned()
            .collect()
    }
}

/// A short device name from a user agent; nothing else of it is kept.
pub fn device_kind(user_agent: &str) -> &'static str {
    let ua = user_agent.to_ascii_lowercase();
    if ua.contains("ipad") {
        "iPad"
    } else if ua.contains("iphone") {
        "iPhone"
    } else if ua.contains("android") {
        "Android"
    } else if ua.contains("mac os") {
        "Mac"
    } else if ua.contains("windows") {
        "Windows"
    } else if ua.contains("linux") {
        "Linux"
    } else {
        "Browser"
    }
}

/// QR code of `text` as an SVG document (black modules on white, 4-module quiet zone).
pub fn qr_svg(text: &str) -> Result<String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).map_err(|e| anyhow!("QR: {e:?}"))?;
    let n = qr.size();
    let border = 4;
    let mut path = String::new();
    for y in 0..n {
        for x in 0..n {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    let dim = n + 2 * border;
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {dim} {dim}\" shape-rendering=\"crispEdges\"><rect width=\"100%\" height=\"100%\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}

/// What Settings shows about the phone view.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PhoneStatus {
    pub enabled: bool,
    pub running: bool,
    #[ts(optional)]
    pub error: Option<String>,
    pub port: u16,
    /// `http://192.168.1.20:47321`, when the computer has a local network address.
    #[ts(optional)]
    pub address: Option<String>,
    pub devices: Vec<Device>,
    pub link_minutes: u32,
}

/// A fresh one-time link and its QR code.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PhoneLink {
    pub url: String,
    pub expires_at: i64,
    pub svg: String,
}

/// The page, with its texts in `lang`.
pub fn page(lang: &str) -> String {
    let keys = [
        "title",
        "updated",
        "readonly",
        "incognito",
        "today",
        "week",
        "month",
        "tokens",
        "limits",
        "no_limits",
        "resets",
        "last30",
        "tools",
        "models",
        "projects",
        "sessions",
        "refresh",
        "disconnected",
        "offline",
        "not_paired",
        "link_used",
        "footer",
        "window_5h",
        "window_weekly",
        "no_project",
        "loading",
    ];
    let strings: serde_json::Map<String, serde_json::Value> = keys
        .iter()
        .map(|k| {
            (
                (*k).to_string(),
                crate::i18n::t(lang, &format!("phone_{k}"), &[]).into(),
            )
        })
        .collect();
    let json = serde_json::Value::Object(strings)
        .to_string()
        .replace('<', "\\u003c");
    PAGE.replace("\"__STRINGS__\"", &json)
        .replace("__LANG__", lang)
}

/// The running server.
pub struct Server {
    server: Arc<tiny_http::Server>,
    thread: Option<JoinHandle<()>>,
    pub port: u16,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server").field("port", &self.port).finish()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Server {
    /// Listen on every IPv4 interface at `port` (0: any free port).
    pub fn start(port: u16, core: Weak<Core>, pairing: Arc<Mutex<Pairing>>) -> Result<Self> {
        let server = tiny_http::Server::http((Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| anyhow!("port {port}: {e}"))?;
        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .unwrap_or(port);
        let server = Arc::new(server);
        let s = server.clone();
        let thread = std::thread::Builder::new()
            .name("phone-view".into())
            .spawn(move || {
                for req in s.incoming_requests() {
                    let (core, pairing) = (core.clone(), pairing.clone());
                    let _ = std::thread::Builder::new()
                        .name("phone-request".into())
                        .spawn(move || handle(req, &core, &pairing));
                }
            })?;
        Ok(Self {
            server,
            thread: Some(thread),
            port,
        })
    }
}

fn header<'a>(req: &'a tiny_http::Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn cookie(req: &tiny_http::Request) -> Option<String> {
    header(req, "cookie")?
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_string())
}

fn h(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn respond<R: std::io::Read>(req: tiny_http::Request, mut r: tiny_http::Response<R>) {
    for (k, v) in [
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        ("X-Frame-Options", "DENY"),
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        r.add_header(h(k, v));
    }
    let _ = req.respond(r);
}

fn html(body: String, status: u16) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    tiny_http::Response::from_string(body)
        .with_status_code(status)
        .with_header(h("Content-Type", "text/html; charset=utf-8"))
}

fn handle(req: tiny_http::Request, core: &Weak<Core>, pairing: &Mutex<Pairing>) {
    let lan = req.remote_addr().is_some_and(|a| is_lan(a.ip()));
    if !lan {
        respond(req, tiny_http::Response::empty(403));
        return;
    }
    let Some(core) = core.upgrade() else {
        respond(req, tiny_http::Response::empty(503));
        return;
    };
    if *req.method() != tiny_http::Method::Get {
        respond(req, tiny_http::Response::empty(405));
        return;
    }
    let now = core.now();
    let lang = core.settings().lang().to_string();
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let paired = cookie(&req).is_some_and(|k| pairing.lock().unwrap().check(&k, now));
    match path {
        "/pair" => {
            let token = query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| *k == "t")
                .map(|(_, v)| v.to_string())
                .unwrap_or_default();
            let kind = device_kind(header(&req, "user-agent").unwrap_or(""));
            match pairing.lock().unwrap().pair(&token, now, kind) {
                Some(key) => {
                    let r = tiny_http::Response::empty(303)
                        .with_header(h("Location", "/"))
                        .with_header(h(
                            "Set-Cookie",
                            &format!(
                                "{COOKIE}={key}; Max-Age={}; Path=/; HttpOnly; SameSite=Strict",
                                DEVICE_TTL_MS / 1000
                            ),
                        ));
                    respond(req, r);
                }
                None => respond(
                    req,
                    html(page(&lang).replace("__STATE__", "link_used"), 403),
                ),
            }
        }
        "/" => {
            let state = if paired { "ok" } else { "not_paired" };
            respond(
                req,
                html(
                    page(&lang).replace("__STATE__", state),
                    if paired { 200 } else { 401 },
                ),
            );
        }
        "/api/summary" if paired => match core.call("phone_summary", serde_json::Value::Null) {
            Ok(v) => respond(
                req,
                tiny_http::Response::from_string(v.to_string())
                    .with_header(h("Content-Type", "application/json")),
            ),
            Err(e) => {
                tracing::warn!("phone summary: {e:#}");
                respond(req, tiny_http::Response::empty(500));
            }
        },
        "/api/summary" => respond(req, tiny_http::Response::empty(401)),
        _ => respond(req, tiny_http::Response::empty(404)),
    }
}

/// Server state kept by [`Core`].
#[derive(Debug, Default)]
pub struct State {
    pub pairing: Arc<Mutex<Pairing>>,
    pub server: Option<Server>,
    /// Why the server could not start, with the port it was tried on.
    pub error: Option<(u16, String)>,
}

impl State {
    /// Start or stop the server to match `want` (the port, or `None` for off).
    pub fn sync(&mut self, want: Option<u16>, core: Weak<Core>) {
        match want {
            None => {
                self.server = None;
                self.error = None;
                self.pairing.lock().unwrap().clear();
            }
            Some(port) => {
                if self.server.as_ref().is_some_and(|s| s.port == port)
                    || self.error.as_ref().is_some_and(|(p, _)| *p == port)
                {
                    return;
                }
                self.server = None;
                match Server::start(port, core, self.pairing.clone()) {
                    Ok(s) => {
                        self.server = Some(s);
                        self.error = None;
                    }
                    Err(e) => {
                        tracing::warn!("phone view: {e:#}");
                        self.error = Some((port, format!("{e:#}")));
                    }
                }
            }
        }
    }
}

/// The address a phone opens for `port`.
pub fn base_url(port: u16) -> Option<String> {
    lan_address().map(|ip| format!("http://{ip}:{port}"))
}

#[cfg(test)]
mod tests;
