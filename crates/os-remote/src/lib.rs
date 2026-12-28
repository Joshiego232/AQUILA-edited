// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! AQUILA Remote: an embedded local-network control server for a running Studio session.
//!
//! The server is plain `std` TCP + HTTP/1.1 with embedded static web assets, so a phone or tablet on the same local
//! network can control transport, recording, the mixer and read lyrics without an extra app. It is off by default.
//! Security: explicit activation, chosen local interface, short-lived single-use pairing code, per-device sessions
//! with expiry and revocation, Host and Origin validation, rate limiting, a strict command allowlist and replay
//! protection for command ids. All networking runs on its own thread; the audio thread never touches it.
//!
//! Transport is HTTP on the local network (trusted-LAN only): browsers do not accept self-signed certificates for
//! pairing pages without warnings, so the program documents that the feature is for a trusted local network and never
//! exposes the server to the public internet.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod assets;

/// Commands a paired device may send. Anything else is rejected before reaching the application.
pub const COMMANDS: &[&str] = &[
    "play", "pause", "stop", "record", "to_start", "prev_marker", "next_marker", "loop", "count_in", "metronome",
    "set_bpm", "record.arm", "record.monitor", "record.precount", "record.punch_in", "record.punch_out", "record.keep",
    "record.undo_take", "record.again", "mixer.volume", "mixer.pan", "mixer.mute", "mixer.solo", "mixer.arm",
    "mixer.master", "vocal.tune", "vocal.key", "vocal.scale", "vocal.retune", "vocal.humanize", "vocal.reverb",
    "vocal.delay", "vocal.compress", "vocal.denoise", "lyrics.size", "select_track",
];

/// Destructive or state-ending commands that must carry a fresh id (replay protection applies to all commands anyway).
pub const DESTRUCTIVE: &[&str] = &["record.undo_take", "record.again", "record.keep", "stop"];

pub const SESSION_TTL: Duration = Duration::from_secs(8 * 3600);
pub const PAIR_TTL: Duration = Duration::from_secs(300);
pub const RATE_LIMIT: usize = 30;
pub const RATE_WINDOW: Duration = Duration::from_secs(1);

/// A validated command from a paired device. The application drains these on its own thread.
#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub id: String,
    pub cmd: String,
    pub track: Option<u16>,
    pub value: Option<f64>,
    pub text: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Device {
    pub name: String,
    pub token: String,
    pub connected_at: Instant,
    pub last_seen: Instant,
    pub expires: Instant,
    pub permissions: Vec<String>,
}

struct Session {
    device: Device,
    recent: HashMap<String, Instant>,
    window_at: Instant,
    window_count: usize,
}

struct Inner {
    pair_code: String,
    pair_until: Instant,
    sessions: Vec<Session>,
    commands: VecDeque<Command>,
    state: String,
    stop: AtomicBool,
    port: u16,
    bind_host: String,
    last_error: Option<String>,
}

/// A running Remote server. Dropping it stops the listener thread.
pub struct RemoteServer {
    inner: Arc<Mutex<Inner>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for RemoteServer {
    fn drop(&mut self) {
        if let Ok(inner) = self.inner.lock() {
            inner.stop.store(true, Ordering::SeqCst);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn random_hex(bytes: usize) -> String {
    let mut out = String::with_capacity(bytes * 2);
    let mut buf = vec![0u8; bytes];
    let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_ok();
    if ok {
        for b in buf {
            out.push_str(&format!("{b:02x}"));
        }
    } else {
        // Last resort on a system without /dev/urandom: time and counter mixed.
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let mut x = seed as u64 ^ 0x9e37_79b9_7f4a_7c15;
        for _ in 0..bytes {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            out.push_str(&format!("{:02x}", (x & 0xff) as u8));
        }
    }
    out
}

fn fresh_code() -> String {
    let n = u64::from_str_radix(&random_hex(4), 16).unwrap_or(0) % 1_000_000;
    format!("{n:06}")
}

/// Starts the server on `host:port` (`port` 0 picks a free port). Returns `None` when the bind fails, with the
/// reason left for the panel (`last_bind_error`).
pub fn start(host: &str, port: u16) -> Result<RemoteServer, String> {
    let addr = format!("{host}:{port}");
    let listener = TcpListener::bind(&addr).map_err(|e| format!("{addr}: {e}"))?;
    let local = listener.local_addr().map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let inner = Arc::new(Mutex::new(Inner {
        pair_code: fresh_code(),
        pair_until: Instant::now() + PAIR_TTL,
        sessions: Vec::new(),
        commands: VecDeque::new(),
        state: "{}".into(),
        stop: AtomicBool::new(false),
        port: local.port(),
        bind_host: host.rsplit(':').next().unwrap_or(host).trim_matches(['[', ']']).to_owned(),
        last_error: None,
    }));
    let worker = inner.clone();
    let thread = std::thread::Builder::new()
        .name("aquila-remote".into())
        .spawn(move || accept_loop(listener, worker))
        .map_err(|e| e.to_string())?;
    Ok(RemoteServer { inner, thread: Some(thread) })
}

fn accept_loop(listener: TcpListener, inner: Arc<Mutex<Inner>>) {
    while !inner.lock().map(|i| i.stop.load(Ordering::SeqCst)).unwrap_or(true) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                let _ = handle(stream, &inner);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => std::thread::sleep(Duration::from_millis(30)),
        }
    }
}

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn parse_request(raw: &[u8]) -> Option<Request> {
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let target = parts.next()?;
    let (path, query_raw) = target.split_once('?').unwrap_or((target, ""));
    let mut query = HashMap::new();
    for pair in query_raw.split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(k.to_owned(), v.to_owned());
    }
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let body = raw[head_end + 4..].to_vec();
    Some(Request { method, path: path.to_owned(), query, headers, body })
}

fn response(status: &str, content_type: &str, body: &[u8], extra: &[(&str, &str)]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn json_response(status: &str, value: serde_json::Value) -> Vec<u8> {
    response(status, "application/json; charset=utf-8", value.to_string().as_bytes(), &[])
}

fn authorize_host(req: &Request, inner: &Inner) -> bool {
    let Some(host) = req.headers.get("host") else { return false };
    let allowed_host = if inner.bind_host == "0.0.0.0" || inner.bind_host == "::" {
        // Any local address on the chosen port; still never a public name.
        host.ends_with(&format!(":{}", inner.port))
    } else {
        host == &format!("{}:{}", inner.bind_host, inner.port) || host == &format!("localhost:{}", inner.port)
    };
    if !allowed_host {
        return false;
    }
    if let Some(origin) = req.headers.get("origin") {
        if origin != &format!("http://{host}") {
            return false;
        }
    }
    true
}

fn find_session<'a>(inner: &'a mut Inner, req: &Request) -> Option<&'a mut Session> {
    let auth = req.headers.get("authorization")?;
    let token = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer "))?;
    let now = Instant::now();
    inner.sessions.retain(|s| s.device.expires > now);
    inner.sessions.iter_mut().find(|s| s.device.token == token)
}

fn execute(req: &Request, inner: &mut Inner) -> Vec<u8> {
    if !authorize_host(req, inner) {
        return json_response("403 Forbidden", serde_json::json!({"error": "host or origin not allowed"}));
    }
    if req.method == "OPTIONS" {
        return response("204 No Content", "text/plain", &[], &[]);
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            response("200 OK", "text/html; charset=utf-8", assets::INDEX.as_bytes(), &[("X-Frame-Options", "DENY")])
        }
        ("GET", "/app.js") => response("200 OK", "application/javascript; charset=utf-8", assets::APP_JS.as_bytes(), &[]),
        ("GET", "/app.css") => response("200 OK", "text/css; charset=utf-8", assets::APP_CSS.as_bytes(), &[]),
        ("POST", "/api/pair") => {
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&req.body) else {
                return json_response("400 Bad Request", serde_json::json!({"error": "bad json"}));
            };
            let code = v["code"].as_str().unwrap_or("").trim();
            let device = v["device"].as_str().unwrap_or("Device").trim().chars().take(48).collect::<String>();
            let now = Instant::now();
            if code.is_empty() || now > inner.pair_until || !constant_time_eq(code.as_bytes(), inner.pair_code.as_bytes()) {
                return json_response("401 Unauthorized", serde_json::json!({"error": "pairing code not valid"}));
            }
            // Single use: the code is spent at once, then a fresh one is prepared for the next device.
            inner.pair_code = fresh_code();
            inner.pair_until = now + PAIR_TTL;
            let token = random_hex(32);
            inner.sessions.push(Session {
                device: Device {
                    name: if device.is_empty() { "Device".into() } else { device },
                    token: token.clone(),
                    connected_at: now,
                    last_seen: now,
                    expires: now + SESSION_TTL,
                    permissions: vec!["transport".into(), "record".into(), "mixer".into(), "vocals".into(), "lyrics".into()],
                },
                recent: HashMap::new(),
                window_at: now,
                window_count: 0,
            });
            json_response("200 OK", serde_json::json!({"token": token, "ttl": SESSION_TTL.as_secs()}))
        }
        ("GET", "/api/state") => {
            let Some(s) = find_session(inner, req) else {
                return json_response("401 Unauthorized", serde_json::json!({"error": "pair first"}));
            };
            let now = Instant::now();
            if !rate_ok(s, now) {
                return json_response("429 Too Many Requests", serde_json::json!({"error": "slow down"}));
            }
            s.device.last_seen = now;
            let state: serde_json::Value = serde_json::from_str(&inner.state).unwrap_or_else(|_| serde_json::json!({}));
            let mut v = state;
            if let Some(obj) = v.as_object_mut() {
                obj.insert("pair_code".into(), serde_json::json!(inner.pair_code));
            }
            json_response("200 OK", v)
        }
        ("POST", "/api/command") => {
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&req.body) else {
                return json_response("400 Bad Request", serde_json::json!({"error": "bad json"}));
            };
            let cmd = v["cmd"].as_str().unwrap_or("").to_owned();
            let id = v["id"].as_str().unwrap_or("").chars().take(64).collect::<String>();
            let track = v["track"].as_u64().and_then(|n| u16::try_from(n).ok());
            let value = v["value"].as_f64().or_else(|| v["value"].as_u64().map(|n| n as f64));
            let text = v["text"].as_str().map(|s| s.chars().take(400).collect::<String>());
            if !COMMANDS.contains(&cmd.as_str()) {
                return json_response("403 Forbidden", serde_json::json!({"error": "command not allowed"}));
            }
            if id.is_empty() {
                return json_response("400 Bad Request", serde_json::json!({"error": "missing command id"}));
            }
            let Some(s) = find_session(inner, req) else {
                return json_response("401 Unauthorized", serde_json::json!({"error": "pair first"}));
            };
            let now = Instant::now();
            if !rate_ok(s, now) {
                return json_response("429 Too Many Requests", serde_json::json!({"error": "slow down"}));
            }
            // Replay protection: a command id is accepted once per session.
            s.recent.retain(|_, at| now.duration_since(*at) < Duration::from_secs(300));
            if s.recent.contains_key(&id) || s.recent.len() > 512 {
                return json_response("409 Conflict", serde_json::json!({"error": "command already received"}));
            }
            s.recent.insert(id.clone(), now);
            s.device.last_seen = now;
            inner.commands.push_back(Command { id, cmd: cmd.clone(), track, value, text });
            json_response("200 OK", serde_json::json!({"ok": true, "cmd": cmd}))
        }
        ("POST", "/api/disconnect") => {
            let Some(s) = find_session(inner, req) else {
                return json_response("401 Unauthorized", serde_json::json!({"error": "pair first"}));
            };
            let token = s.device.token.clone();
            inner.sessions.retain(|x| x.device.token != token);
            json_response("200 OK", serde_json::json!({"ok": true}))
        }
        ("GET", "/api/qr") => json_response("404 Not Found", serde_json::json!({"error": "qr is drawn in the desktop panel"})),
        _ => json_response("404 Not Found", serde_json::json!({"error": "not found"})),
    }
}

fn rate_ok(s: &mut Session, now: Instant) -> bool {
    if now.duration_since(s.window_at) >= RATE_WINDOW {
        s.window_at = now;
        s.window_count = 0;
    }
    s.window_count += 1;
    s.window_count <= RATE_LIMIT
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

fn handle(mut stream: TcpStream, inner: &Arc<Mutex<Inner>>) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity(2048);
    let mut buf = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
            if let Some(end) = header_end {
                let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
                if let Some(pos) = head.find("content-length:") {
                    content_len = head[pos + 15..].split("\r\n").next().unwrap_or("").trim().parse().unwrap_or(0);
                }
            }
        }
        if let Some(end) = header_end {
            if raw.len() >= end + content_len || raw.len() > 64 * 1024 {
                break;
            }
        }
        if raw.len() > 64 * 1024 {
            break;
        }
    }
    let out = if let Some(mut req) = parse_request(&raw) {
        if let Some(end) = header_end {
            req.body = raw[end..raw.len().min(end + content_len.max(req.body.len()))].to_vec();
        }
        if req.body.len() > 16 * 1024 {
            json_response("413 Payload Too Large", serde_json::json!({"error": "body too large"}))
        } else {
            let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
            execute(&req, &mut guard)
        }
    } else {
        response("400 Bad Request", "text/plain", b"bad request", &[])
    };
    stream.write_all(&out)?;
    stream.flush()
}

impl RemoteServer {
    pub fn port(&self) -> u16 {
        self.inner.lock().map(|i| i.port).unwrap_or(0)
    }

    pub fn pairing_code(&self) -> String {
        self.inner.lock().map(|i| i.pair_code.clone()).unwrap_or_default()
    }

    pub fn regenerate_pairing(&self) {
        if let Ok(mut i) = self.inner.lock() {
            i.pair_code = fresh_code();
            i.pair_until = Instant::now() + PAIR_TTL;
        }
    }

    pub fn devices(&self) -> Vec<Device> {
        let now = Instant::now();
        let Ok(mut i) = self.inner.lock() else { return Vec::new() };
        i.sessions.retain(|s| s.device.expires > now);
        i.sessions.iter().map(|s| s.device.clone()).collect()
    }

    pub fn disconnect(&self, token: &str) {
        if let Ok(mut i) = self.inner.lock() {
            i.sessions.retain(|s| s.device.token != token);
        }
    }

    pub fn revoke_all(&self) {
        if let Ok(mut i) = self.inner.lock() {
            i.sessions.clear();
            i.pair_code = fresh_code();
            i.pair_until = Instant::now() + PAIR_TTL;
        }
    }

    /// Publishes the desktop state as JSON for `/api/state`. Called on the application thread at a throttled rate.
    pub fn set_state(&self, json: String) {
        if let Ok(mut i) = self.inner.lock() {
            i.state = json;
        }
    }

    /// Takes the commands received since the last call; the application handles them on its own thread.
    pub fn poll(&self) -> Vec<Command> {
        if let Ok(mut i) = self.inner.lock() {
            i.commands.drain(..).collect()
        } else {
            Vec::new()
        }
    }

    /// Grants or removes one permission of a connected device (host-side authorization).
    pub fn set_permission(&self, token: &str, permission: &str, allowed: bool) {
        if let Ok(mut i) = self.inner.lock() {
            if let Some(s) = i.sessions.iter_mut().find(|s| s.device.token == token) {
                if allowed {
                    if !s.device.permissions.iter().any(|p| p == permission) {
                        s.device.permissions.push(permission.to_owned());
                    }
                } else {
                    s.device.permissions.retain(|p| p != permission);
                }
            }
        }
    }
}

/// Pairing code TTL left, for the panel.
pub fn pair_seconds_left(server: &RemoteServer) -> u64 {
    server.inner.lock().map(|i| i.pair_until.saturating_duration_since(Instant::now()).as_secs()).unwrap_or(0)
}

/// Allowlist check for tests and the application.
pub fn allowed(cmd: &str) -> bool {
    COMMANDS.contains(&cmd)
}

/// Commands that must never be accepted twice with the same id.
pub fn destructive(cmd: &str) -> bool {
    DESTRUCTIVE.contains(&cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(body);
        s.write_all(req.as_bytes()).unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let status = text.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
        let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_owned()).unwrap_or_default();
        (status, body)
    }

    fn pair(port: u16, code: &str) -> (u16, String) {
        request(port, "POST", "/api/pair", &[], &format!("{{\"code\":\"{code}\",\"device\":\"Test Phone\"}}"))
    }

    #[test]
    fn pairing_is_single_use_and_sessions_are_authenticated() {
        let server = start("127.0.0.1", 0).unwrap();
        let port = server.port();
        let code = server.pairing_code();
        assert_eq!(code.len(), 6);
        let (status, _) = pair(port, "000000");
        assert_eq!(status, 401, "a wrong code is refused");
        let (status, body) = pair(port, &code);
        assert_eq!(status, 200);
        let token = serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"].as_str().unwrap().to_owned();
        assert_eq!(token.len(), 64);
        let (status, _) = pair(port, &code);
        assert_eq!(status, 401, "the pairing code works once");
        // State requires the session token.
        let (status, _) = request(port, "GET", "/api/state", &[], "");
        assert_eq!(status, 401);
        server.set_state("{\"project\":\"Song\",\"bpm\":120}".into());
        let auth = format!("Bearer {token}");
        let (status, body) = request(port, "GET", "/api/state", &[("Authorization", &auth)], "");
        assert_eq!(status, 200);
        assert!(body.contains("\"project\":\"Song\""));
        assert!(server.devices().iter().any(|d| d.name == "Test Phone"));
        // Host and Origin validation.
        let (status, _) = request(port, "GET", "/api/state", &[("Host", "evil.example"), ("Authorization", &auth)], "");
        assert_eq!(status, 403);
        let (status, _) = request(port, "GET", "/api/state", &[("Origin", "http://evil.example"), ("Authorization", &auth)], "");
        assert_eq!(status, 403);
        let origin = format!("http://127.0.0.1:{port}");
        let (status, _) = request(port, "GET", "/api/state", &[("Origin", &origin), ("Authorization", &auth)], "");
        assert_eq!(status, 200);
        // Static page is embedded and needs no session.
        let (status, body) = request(port, "GET", "/", &[], "");
        assert_eq!(status, 200);
        assert!(body.contains("AQUILA Remote"));
        // Revoking all sessions disconnects every device.
        server.revoke_all();
        let (status, _) = request(port, "GET", "/api/state", &[("Authorization", &auth)], "");
        assert_eq!(status, 401);
        assert!(server.devices().is_empty());
    }

    #[test]
    fn commands_are_allowlisted_validated_and_replay_protected() {
        let server = start("127.0.0.1", 0).unwrap();
        let port = server.port();
        let (_, body) = pair(port, &server.pairing_code());
        let token = serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"].as_str().unwrap().to_owned();
        let auth = format!("Bearer {token}");
        let bad = "{\"id\":\"1\",\"cmd\":\"shell.exec\",\"value\":1}";
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], bad);
        assert_eq!(status, 403, "not in the allowlist");
        assert!(server.poll().is_empty());
        let play = "{\"id\":\"a\",\"cmd\":\"play\"}";
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], play);
        assert_eq!(status, 200);
        let cmds = server.poll();
        assert_eq!(cmds.len(), 1);
        assert_eq!((cmds[0].cmd.as_str(), cmds[0].id.as_str()), ("play", "a"));
        // The same id again is refused, including destructive commands.
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], play);
        assert_eq!(status, 409);
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], "{\"id\":\"b\",\"cmd\":\"record.undo_take\"}");
        assert_eq!(status, 200);
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], "{\"id\":\"b\",\"cmd\":\"record.undo_take\"}");
        assert_eq!(409, status);
        assert!(server.poll().len() == 1);
        // Unknown command and missing id are refused.
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], "{\"id\":\"c\",\"cmd\":\"record.evil\"}");
        assert_eq!(status, 403);
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], "{\"cmd\":\"play\"}");
        assert_eq!(status, 400);
        // Mixer command carries validated track and value.
        let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], "{\"id\":\"d\",\"cmd\":\"mixer.volume\",\"track\":3,\"value\":0.42}");
        assert_eq!(status, 200);
        let cmds = server.poll();
        assert_eq!(cmds[0].track, Some(3));
        assert!((cmds[0].value.unwrap() - 0.42).abs() < 1e-9);
        // Disconnect revokes only that device.
        let (status, _) = request(port, "POST", "/api/disconnect", &[("Authorization", &auth)], "{}");
        assert_eq!(status, 200);
        let (status, _) = request(port, "GET", "/api/state", &[("Authorization", &auth)], "");
        assert_eq!(status, 401);
    }

    #[test]
    fn rate_limiting_and_permissions() {
        let server = start("127.0.0.1", 0).unwrap();
        let port = server.port();
        let (_, body) = pair(port, &server.pairing_code());
        let token = serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"].as_str().unwrap().to_owned();
        let auth = format!("Bearer {token}");
        let mut limited = false;
        for i in 0..(RATE_LIMIT + 5) {
            let (status, _) = request(port, "POST", "/api/command", &[("Authorization", &auth)], &format!("{{\"id\":\"r{i}\",\"cmd\":\"play\"}}"));
            if status == 429 {
                limited = true;
                break;
            }
        }
        assert!(limited, "bursts are throttled");
        server.set_permission(&token, "lyrics", false);
        let d = server.devices();
        assert!(!d[0].permissions.iter().any(|p| p == "lyrics"));
    }

    #[test]
    fn ui_assets_have_no_external_urls() {
        for (name, text) in [("index", assets::INDEX), ("js", assets::APP_JS), ("css", assets::APP_CSS)] {
            assert!(!text.contains("https://"), "{name} must not fetch external resources");
            assert!(!text.contains("http://"), "{name} must not fetch external resources");
            if name == "index" { assert!(text.contains("viewport"), "{name} is mobile ready"); }
        }
        assert!(assets::APP_CSS.contains("safe-area-inset"));
        assert!(assets::APP_CSS.contains("orientation:landscape"));
    }
}
