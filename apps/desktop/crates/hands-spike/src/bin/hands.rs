//! The hands: an MCP server on `exp/enet/mcp/1`, confined to `--root`.
//!
//! `hands --root <dir> --key <file> --allow <head endpoint id>... [--ticket-file <f>] [--audit <f>]`
//!
//! Only `--allow`ed endpoints get past the eNet Access hook. Every call is
//! audited (JSON lines), refused ones too.

use std::{
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use enet_core::{EndpointId, NetConfig, Node};
use hands_spike::{load_identity, MAX_FRAME, MCP_ALPN};
use iroh::{
    endpoint::Connection,
    protocol::{AcceptError, ProtocolHandler},
};
use serde_json::{json, Value};

struct State {
    root: PathBuf,
    host: String,
    audit: Mutex<std::fs::File>,
    #[cfg(feature = "computer")]
    computer: Mutex<Option<emcp::Client>>,
}

#[derive(Clone)]
struct Hands(Arc<State>);

impl std::fmt::Debug for Hands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hands")
    }
}

impl ProtocolHandler for Hands {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let peer = conn.remote_id();
        eprintln!("CONNECT {} alpn={}", peer.fmt_short(), String::from_utf8_lossy(conn.alpn()));
        loop {
            let (mut send, mut recv) = match conn.accept_bi().await {
                Ok(s) => s,
                Err(_) => break,
            };
            let state = self.0.clone();
            tokio::spawn(async move {
                let Ok(bytes) = recv.read_to_end(MAX_FRAME).await else { return };
                let started = Instant::now();
                let (response, label, ok) = handle(&state, &bytes).await;
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                state.audit(&peer, &label, ok, ms);
                let _ = send.write_all(response.to_string().as_bytes()).await;
                let _ = send.finish();
            });
        }
        eprintln!("CLOSED {}", peer.fmt_short());
        Ok(())
    }
}

impl State {
    fn audit(&self, peer: &EndpointId, label: &str, ok: bool, ms: f64) {
        let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
        let line = json!({ "t": t, "head": peer.to_string(), "call": label, "ok": ok, "ms": (ms * 100.0).round() / 100.0 });
        let _ = writeln!(self.audit.lock().unwrap(), "{line}");
    }

    /// `path` inside the root, or a refusal. Relative = from the root.
    fn resolve(&self, path: &str) -> Result<PathBuf, String> {
        let raw = Path::new(path);
        let joined = if raw.is_absolute() { raw.to_path_buf() } else { self.root.join(raw) };
        // Canonicalize the deepest existing ancestor (a file to write may not exist yet).
        let mut existing = joined.clone();
        let mut rest = Vec::new();
        while !existing.exists() {
            let Some(name) = existing.file_name() else { break };
            rest.push(name.to_os_string());
            if !existing.pop() {
                break;
            }
        }
        let mut real = existing.canonicalize().map_err(|e| format!("{path}: {e}"))?;
        for part in rest.iter().rev() {
            if part == ".." {
                return Err(format!("refused: {path} leaves the hands root"));
            }
            real.push(part);
        }
        if !real.starts_with(&self.root) {
            return Err(format!("refused: {path} is outside the hands root {}", self.root.display()));
        }
        Ok(real)
    }
}

fn tools() -> Value {
    let mut list = vec![
        json!({ "name": "shell_run", "description": "Run a shell command (/bin/sh -c) on the hands machine. cwd defaults to the hands root.", "inputSchema": { "type": "object", "properties": { "cmd": { "type": "string" }, "cwd": { "type": "string" }, "timeoutMs": { "type": "integer" } }, "required": ["cmd"] } }),
        json!({ "name": "fs_read", "description": "Read a text file on the hands machine (inside the hands root), numbered lines.", "inputSchema": { "type": "object", "properties": { "path": { "type": "string" }, "offset": { "type": "integer", "description": "first line, 1-based" }, "limit": { "type": "integer" } }, "required": ["path"] } }),
        json!({ "name": "fs_write", "description": "Write (create or replace) a file on the hands machine, inside the hands root.", "inputSchema": { "type": "object", "properties": { "path": { "type": "string" }, "content": { "type": "string" } }, "required": ["path", "content"] } }),
        json!({ "name": "fs_edit", "description": "Replace exactly one occurrence of `old` with `new` in a file on the hands machine.", "inputSchema": { "type": "object", "properties": { "path": { "type": "string" }, "old": { "type": "string" }, "new": { "type": "string" } }, "required": ["path", "old", "new"] } }),
        json!({ "name": "fs_list", "description": "List a directory on the hands machine, inside the hands root.", "inputSchema": { "type": "object", "properties": { "path": { "type": "string" } } } }),
    ];
    if cfg!(feature = "computer") {
        list.push(json!({ "name": "computer_screenshot", "description": "The hands machine's screen now, as a WebP fitted to at most 1280x800.", "inputSchema": { "type": "object", "properties": { "quality": { "type": "number", "description": "WebP quality 1-100, default 80" } } } }));
    }
    Value::Array(list)
}

async fn handle(state: &Arc<State>, bytes: &[u8]) -> (Value, String, bool) {
    let request: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => return (json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": e.to_string() } }), "parse".into(), false),
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("").to_string();
    let params = request.get("params").cloned().unwrap_or(json!({}));
    let reply = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
    match method.as_str() {
        "initialize" => {
            let version = params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18"));
            let instructions = format!(
                "These tools run on the HANDS machine `{}`, not where you think: your own shell and file tools are switched off. The hands root (default cwd, the only place fs_* may touch) is {}.",
                state.host,
                state.root.display()
            );
            (reply(json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": "hands", "version": "0.0.0-spike" }, "instructions": instructions })), method, true)
        }
        "ping" => (reply(json!({})), method, true),
        "tools/list" => (reply(json!({ "tools": tools() })), method, true),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let started = Instant::now();
            let outcome = call(state, &name, &args).await;
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let ok = outcome.is_ok();
            let (content, is_error) = match outcome {
                Ok(content) => (content, false),
                Err(text) => (json!([{ "type": "text", "text": text }]), true),
            };
            (reply(json!({ "content": content, "isError": is_error, "_meta": { "handsMs": ms } })), format!("tools/call {name}"), ok)
        }
        _ => (json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("unknown method {method}") } }), method, false),
    }
}

fn text(s: impl Into<String>) -> Value {
    json!([{ "type": "text", "text": s.into() }])
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("missing `{key}`"))
}

async fn call(state: &Arc<State>, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "shell_run" => {
            let cmd = arg(args, "cmd")?;
            let cwd = match args.get("cwd").and_then(Value::as_str) {
                Some(c) => state.resolve(c)?,
                None => state.root.clone(),
            };
            let timeout = Duration::from_millis(args.get("timeoutMs").and_then(Value::as_u64).unwrap_or(120_000));
            let child = tokio::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(cmd)
                .current_dir(&cwd)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| e.to_string())?;
            let out = tokio::time::timeout(timeout, child.wait_with_output()).await.map_err(|_| format!("timed out after {timeout:?} (killed)"))?.map_err(|e| e.to_string())?;
            let mut body = String::from_utf8_lossy(&out.stdout).to_string();
            body.push_str(&String::from_utf8_lossy(&out.stderr));
            let truncated = body.len() > 30_000;
            if truncated {
                body.truncate(30_000);
            }
            let code = out.status.code().unwrap_or(-1);
            Ok(text(format!("exit {code}{}\n{body}", if truncated { " (output truncated)" } else { "" })))
        }
        "fs_read" => {
            let path = state.resolve(arg(args, "path")?)?;
            let body = tokio::fs::read_to_string(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(2000) as usize;
            let numbered: Vec<String> = body.lines().enumerate().skip(offset - 1).take(limit).map(|(i, l)| format!("{:>6}\t{l}", i + 1)).collect();
            Ok(text(numbered.join("\n")))
        }
        "fs_write" => {
            let path = state.resolve(arg(args, "path")?)?;
            let content = arg(args, "content")?;
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(|e| e.to_string())?;
            }
            tokio::fs::write(&path, content).await.map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(text(format!("wrote {} bytes to {}", content.len(), path.display())))
        }
        "fs_edit" => {
            let path = state.resolve(arg(args, "path")?)?;
            let (old, new) = (arg(args, "old")?, arg(args, "new")?);
            let body = tokio::fs::read_to_string(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
            match body.matches(old).count() {
                1 => {}
                n => return Err(format!("`old` occurs {n} times, expected exactly 1")),
            }
            tokio::fs::write(&path, body.replacen(old, new, 1)).await.map_err(|e| e.to_string())?;
            Ok(text(format!("edited {}", path.display())))
        }
        "fs_list" => {
            let path = state.resolve(args.get("path").and_then(Value::as_str).unwrap_or("."))?;
            let mut dir = tokio::fs::read_dir(&path).await.map_err(|e| format!("{}: {e}", path.display()))?;
            let mut names = Vec::new();
            while let Some(entry) = dir.next_entry().await.map_err(|e| e.to_string())? {
                let kind = if entry.file_type().await.map(|t| t.is_dir()).unwrap_or(false) { "/" } else { "" };
                names.push(format!("{}{kind}", entry.file_name().to_string_lossy()));
            }
            names.sort();
            Ok(text(names.join("\n")))
        }
        #[cfg(feature = "computer")]
        "computer_screenshot" => {
            let quality = args.get("quality").and_then(Value::as_f64).unwrap_or(80.0) as f32;
            let state = state.clone();
            tokio::task::spawn_blocking(move || screenshot(&state, quality)).await.map_err(|e| e.to_string())?
        }
        _ => Err(format!("unknown tool {name}")),
    }
}

/// epilot's `screenshot` (its loopback MCP endpoint), PNG -> WebP.
#[cfg(feature = "computer")]
fn screenshot(state: &State, quality: f32) -> Result<Value, String> {
    let timeout = Duration::from_secs(20);
    let t0 = Instant::now();
    let mut guard = state.computer.lock().unwrap();
    if guard.is_none() {
        let grant = epilot::grant("exp2373-spike-hands", "EXP-2373 spike")?;
        let upstream = emcp::Upstream { name: "computer".into(), url: grant.url.clone(), headers: vec![("Authorization".into(), format!("Bearer {}", grant.token))] };
        *guard = Some(emcp::Client::connect(&upstream, "hands-spike", timeout).map_err(|e| format!("{e:?}"))?);
    }
    let result = guard.as_ref().unwrap().call("screenshot", json!({}), timeout).map_err(|e| format!("{e:?}"))?;
    drop(guard);
    let t_png = t0.elapsed();
    let content = result.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
    let image = content.iter().find(|c| c.get("type").and_then(Value::as_str) == Some("image"));
    let Some(data) = image.and_then(|c| c.get("data")).and_then(Value::as_str) else {
        return Err(format!("epilot answered without an image: {result}"));
    };
    let png = data_encoding::BASE64.decode(data.as_bytes()).map_err(|e| e.to_string())?;
    let rgba = image::load_from_memory_with_format(&png, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = rgba.dimensions();
    let webp = webp::Encoder::from_rgba(rgba.as_raw(), w, h).encode(quality).to_vec();
    let total = t0.elapsed();
    let note = format!(
        "{w}x{h} WebP q{quality}: {} KB (PNG was {} KB); epilot capture+PNG {:.0} ms, WebP {:.0} ms",
        webp.len() / 1024,
        png.len() / 1024,
        t_png.as_secs_f64() * 1000.0,
        (total - t_png).as_secs_f64() * 1000.0
    );
    Ok(json!([
        { "type": "image", "data": data_encoding::BASE64.encode(&webp), "mimeType": "image/webp" },
        { "type": "text", "text": note }
    ]))
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (mut root, mut key, mut ticket_file, mut audit, mut allow) = (None, None, None, None, Vec::new());
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("value");
        match a.as_str() {
            "--root" => root = Some(PathBuf::from(v())),
            "--key" => key = Some(PathBuf::from(v())),
            "--ticket-file" => ticket_file = Some(PathBuf::from(v())),
            "--audit" => audit = Some(PathBuf::from(v())),
            "--allow" => allow.push(EndpointId::from_str(&v()).expect("endpoint id")),
            other => panic!("unknown arg {other}"),
        }
    }
    let root = root.expect("--root").canonicalize().expect("root exists");
    let identity = load_identity(&key.expect("--key"));
    let audit_path = audit.unwrap_or_else(|| root.with_extension("audit.jsonl"));
    let host = std::process::Command::new("uname").arg("-n").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let state = Arc::new(State {
        root: root.clone(),
        host,
        audit: Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&audit_path).expect("audit file")),
        #[cfg(feature = "computer")]
        computer: Mutex::new(None),
    });
    let config = NetConfig { allowed_peers: allow.clone(), ..NetConfig::default() };
    let hands = Hands(state);
    let node = Node::start_with(config, identity, move |router| router.accept(MCP_ALPN, hands)).await.expect("node starts");
    node.online(Duration::from_secs(20)).await.expect("relay connection");
    // Let the direct addresses settle into the ticket.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let ticket = node.ticket().to_string();
    if let Some(f) = ticket_file {
        std::fs::write(f, &ticket).expect("ticket file");
    }
    println!("ID {}", node.endpoint_id());
    println!("TICKET {ticket}");
    println!("ROOT {}", root.display());
    println!("AUDIT {}", audit_path.display());
    println!("ALLOW {}", allow.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(","));
    let mut events = node.events().expect("events");
    while let Some(e) = events.recv().await {
        if let enet_core::Event::PeerRefused { peer, alpn } = e {
            eprintln!("REFUSED {} alpn={}", peer, String::from_utf8_lossy(&alpn));
        }
    }
}
