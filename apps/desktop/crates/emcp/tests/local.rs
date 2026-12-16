//! #EXP-2805: LOCAL grants. A local grant's token opens nothing anywhere
//! but the host process's own socket; any other process is whoever the
//! host's resolvers say it is (Linux: the run holding its loopback
//! connection; elsewhere: the peer of the socket the relay connects), no
//! header read. The device's resolvers are tested where they live
//! (`eagent::run_peers`) and end to end in `coding` (`local_endpoint`).
#![cfg(unix)]

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use emcp::{Caller, Client, ClientError, Server, ServerInfo, SessionId, ToolProvider, Upstream};
use serde_json::{json, Value};

const T: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
}

impl ToolProvider for Fake {
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(vec![json!({ "name": "click", "inputSchema": { "type": "object" } })])
    }

    fn call(&self, caller: &Caller, name: &str, _arguments: Value) -> Value {
        self.calls.lock().unwrap().push(format!("{} {name}", caller.session_id));
        json!({ "content": [{ "type": "text", "text": "clicked" }] })
    }
}

fn info() -> ServerInfo {
    ServerInfo { name: "computer".into(), version: "1.0.0".into(), instructions: None }
}

fn id(session: &str) -> SessionId {
    SessionId::new(session).unwrap()
}

fn upstream(url: &str, token: &str) -> Upstream {
    Upstream { name: "computer".into(), url: url.to_string(), headers: vec![("Authorization".into(), emcp::ecore::bearer_header(token))] }
}

/// A `tools/call` of `click` from ANOTHER process (curl, a child of this
/// one), over the socket or a URL: `(HTTP status, body)`.
fn call_from_another_process(socket: Option<&str>, url: &str, token: Option<&str>) -> (u16, String) {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "click", "arguments": {} } }).to_string();
    let mut command = Command::new("curl");
    command.args(["-s", "-o", "-", "-w", "\n%{http_code}", "-X", "POST", "-H", "Content-Type: application/json", "-H", "Accept: application/json, text/event-stream"]);
    if let Some(socket) = socket {
        command.args(["--unix-socket", socket]);
    }
    if let Some(token) = token {
        command.args(["-H", &format!("Authorization: Bearer {token}")]);
    }
    let out = command.args(["--data", &body, url]).output().expect("curl runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    (status.trim().parse().unwrap_or(0), body.to_string())
}

/// Every resolver-dependent case in ONE test: the resolvers are process-wide.
#[test]
fn a_local_grant_admits_by_who_connects_and_never_by_its_token() {
    // Who another process is (by pid on the socket, by the connection it
    // holds on loopback), as the test says.
    static WHO: Mutex<Option<&'static str>> = Mutex::new(None);
    let who = || WHO.lock().unwrap().map(|session| SessionId::new(session).unwrap());
    emcp::local::set_resolver(move |_pid| who());
    // The holder is the real process holding the socket (its pid is pinned
    // by the server); WHO says which run it belongs to.
    #[cfg(target_os = "linux")]
    emcp::local::set_socket_resolver(move |inode| Some((holder_of(inode)?, who()?)));

    let fake = Arc::new(Fake::default());
    let server = Server::serve(info(), fake.clone()).unwrap();
    let token = server.grant_local(&id("s1"), "EXP-1");
    let url = server.local_url().unwrap();
    let socket = emcp::local::socket_of(&url).unwrap().to_str().unwrap().to_string();

    // The socket and its directory: this user's, 0600 and 0700, no symlink.
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(&socket).unwrap();
        assert_eq!(meta.mode() & 0o777, 0o600);
        let dir = std::fs::symlink_metadata(std::path::Path::new(&socket).parent().unwrap()).unwrap();
        assert!(dir.file_type().is_dir());
        assert_eq!(dir.mode() & 0o777, 0o700);
    }

    // What a run is handed: Linux, the loopback URL itself (no header);
    // elsewhere the relay to the socket.
    let run_endpoint = emcp::local::run_endpoint(&url, token.as_str()).unwrap();
    // Where the run's own processes call: `(socket, url)` for curl.
    let (run_socket, run_url) = match &run_endpoint {
        emcp::local::RunEndpoint::Http(loopback) => {
            assert_eq!(loopback, &format!("{}/{}", server.url(), emcp::local::run_path(token.as_str())));
            (None, loopback.clone())
        }
        emcp::local::RunEndpoint::Stdio { args, .. } => {
            assert_eq!(args[1], socket);
            (Some(socket.as_str()), "http://localhost/mcp".to_string())
        }
    };
    let call = |token: Option<&str>| call_from_another_process(run_socket, &run_url, token);

    // Somebody the host does not name: refused, with or without the token
    // (the token on loopback included: valid, and still nothing).
    *WHO.lock().unwrap() = None;
    assert_eq!(call(Some(token.as_str())).0, 401);
    assert_eq!(call(None).0, 401);
    assert_eq!(call_from_another_process(None, server.url(), Some(token.as_str())).0, 401);
    assert!(matches!(Client::connect(&upstream(server.url(), token.as_str()), "t", T), Err(ClientError::Unauthorized)));

    // A process the host names as s1: served as s1, no header needed.
    *WHO.lock().unwrap() = Some("s1");
    let (status, body) = call(None);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("clicked"), "{body}");
    assert_eq!(fake.calls.lock().unwrap().as_slice(), ["s1 click"]);
    // Linux: only the host itself speaks on the socket; the run's own
    // processes come over loopback.
    if cfg!(target_os = "linux") {
        assert_eq!(call_from_another_process(Some(&socket), "http://localhost/mcp", None).0, 401);
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
    }

    // W1: a browser the run started holds its connections too; what a web
    // page can send is refused although the holder is the run's: another
    // Host (DNS rebinding), an Origin, a cross-site fetch, a simple content
    // type, a CORS preflight (never answered with Access-Control-*), another
    // path; and the bare URL needs a bearer as before.
    #[cfg(target_os = "linux")]
    {
        let port = server.url().trim_start_matches("http://127.0.0.1:").split('/').next().unwrap().to_string();
        let served = fake.calls.lock().unwrap().len();
        let json = "Content-Type: application/json";
        assert_eq!(curl(&run_url, &["-H", json]).0, 200);
        assert_eq!(curl(&run_url, &["-H", json, "-H", &format!("Host: localhost:{port}")]).0, 200);
        assert_eq!(curl(&run_url, &["-H", json, "-H", &format!("Host: rebound.example:{port}")]).0, 403);
        assert_eq!(curl(&run_url, &["-H", json, "-H", "Host: 127.0.0.1"]).0, 403);
        assert_eq!(curl(&run_url, &["-H", json, "-H", "Origin: http://127.0.0.1"]).0, 403);
        assert_eq!(curl(&run_url, &["-H", json, "-H", "Origin: null"]).0, 403);
        assert_eq!(curl(&run_url, &["-H", json, "-H", "Sec-Fetch-Site: cross-site"]).0, 403);
        assert_eq!(curl(&run_url, &["-H", "Content-Type: text/plain"]).0, 403);
        assert_eq!(curl(&run_url, &["-H", "Content-Type: application/x-www-form-urlencoded"]).0, 403);
        assert_eq!(curl(&run_url, &["-H", "Content-Type: application/json, text/plain"]).0, 403);
        let (status, headers) = curl(&run_url, &["-X", "OPTIONS", "-H", "Origin: http://evil.example", "-H", "Access-Control-Request-Method: POST"]);
        assert_eq!(status, 403);
        assert!(!headers.to_ascii_lowercase().contains("access-control-"), "{headers}");
        let (_, headers) = curl(&run_url, &["-H", json]);
        assert!(!headers.to_ascii_lowercase().contains("access-control-"), "{headers}");
        assert_eq!(curl(&format!("{}/{}", server.url(), "0".repeat(32)), &["-H", json]).0, 401);
        assert_eq!(curl(server.url(), &["-H", json]).0, 401);
        assert_eq!(fake.calls.lock().unwrap().len(), served + 3);
    }

    // A process of another session (no grant here): refused, never s1's.
    *WHO.lock().unwrap() = Some("s2");
    let served = fake.calls.lock().unwrap().len();
    assert_eq!(call(Some(token.as_str())).0, 401);
    assert_eq!(fake.calls.lock().unwrap().len(), served);

    // The host itself, with the token on the socket (code mode's
    // in-process upstream).
    let own = Client::connect(&upstream(&url, token.as_str()), "t", T).unwrap();
    own.call("click", json!({}), T).unwrap();
    assert_eq!(fake.calls.lock().unwrap().last().unwrap(), "s1 click");
    // The host itself without a valid token: refused.
    assert!(matches!(Client::connect(&upstream(&url, &"0".repeat(64)), "t", T), Err(ClientError::Unauthorized)));

    // The reviewer's sequence: a connection the run's process opened and
    // used, kept by another process after the connector exited, is not
    // served again, even when its pid would resolve to the run (the stand-in
    // resolver says s1 for every pid: a reused pid).
    #[cfg(target_os = "linux")]
    if Command::new("python3").arg("--version").output().is_ok() {
        *WHO.lock().unwrap() = Some("s1");
        let served = fake.calls.lock().unwrap().len();
        assert_eq!(kept_connection(&run_url), ("200".to_string(), "401".to_string()));
        assert_eq!(fake.calls.lock().unwrap().len(), served + 1);
    }

    // The host's own socket serves ONE request per connection: a kept
    // connection is never served again (on macOS its peer was only a pid).
    {
        use std::io::{Read, Write};
        let request = json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" }).to_string();
        let one = format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n\r\n{request}",
            token.as_str(),
            request.len()
        );
        let mut stream = std::os::unix::net::UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(T)).unwrap();
        stream.write_all(format!("{one}{one}").as_bytes()).unwrap();
        let mut answers = String::new();
        let _ = stream.read_to_string(&mut answers);
        assert_eq!(answers.matches("HTTP/1.1 ").count(), 1, "{answers}");
        assert!(answers.starts_with("HTTP/1.1 200"), "{answers}");
    }

    // The run ended: its tree reads why on its next call.
    *WHO.lock().unwrap() = Some("s1");
    let served = fake.calls.lock().unwrap().len();
    server.revoke(&id("s1"));
    let (status, body) = call(None);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("ended this session's access"), "{body}");
    assert_eq!(fake.calls.lock().unwrap().len(), served);
}

/// curl POSTs a `tools/call` of `click` to `url` with `args` (curl's own
/// Content-Type is overridden by an `-H`): `(HTTP status, response headers)`.
#[cfg(target_os = "linux")]
fn curl(url: &str, args: &[&str]) -> (u16, String) {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "click", "arguments": {} } }).to_string();
    let out = Command::new("curl")
        .args(["-s", "-D", "-", "-o", "/dev/null", "-w", "\n%{http_code}", "-H", "Accept: application/json, text/event-stream"])
        .args(args)
        .args(["--data", &body, url])
        .output()
        .expect("curl runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (headers, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    (status.trim().parse().unwrap_or(0), headers.to_string())
}

/// The pid holding `socket:[inode]` (any process of this user's).
#[cfg(target_os = "linux")]
fn holder_of(inode: u64) -> Option<u32> {
    let wanted = format!("socket:[{inode}]");
    std::fs::read_dir("/proc").ok()?.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok()).find(|pid| {
        std::fs::read_dir(format!("/proc/{pid}/fd"))
            .map(|fds| fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target.as_os_str() == wanted.as_str())))
            .unwrap_or(false)
    })
}

/// python keeps one connection to `url`, calls, then its process exits
/// and a forked child that inherited the connection calls again on it:
/// `(first status, second status)`.
#[cfg(target_os = "linux")]
fn kept_connection(url: &str) -> (String, String) {
    let (host_port, path) = url.trim_start_matches("http://").split_once('/').unwrap();
    let (_, port) = host_port.split_once(':').unwrap();
    let out = std::env::temp_dir().join(format!("emcp-kept-{}", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let script = format!(
        r#"import http.client, os, time
body = '{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"click","arguments":{{}}}}}}'
c = http.client.HTTPConnection("127.0.0.1", {port})
def call():
    c.request("POST", "/{path}", body, {{"Content-Type": "application/json", "Accept": "application/json, text/event-stream"}})
    r = c.getresponse()
    r.read()
    return r.status
first = call()
parent = os.getpid()
if os.fork():
    os._exit(0)
while os.getppid() == parent:
    time.sleep(0.02)
open("{out}.tmp", "w").write("%d %d" % (first, call()))
os.rename("{out}.tmp", "{out}")
"#,
        out = out.display()
    );
    assert!(Command::new("python3").args(["-I", "-c", &script]).status().unwrap().success());
    let deadline = std::time::Instant::now() + T;
    while !out.exists() {
        assert!(std::time::Instant::now() < deadline, "the kept connection never answered");
        std::thread::sleep(Duration::from_millis(50));
    }
    let text = std::fs::read_to_string(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (first, second) = text.split_once(' ').unwrap();
    (first.to_string(), second.to_string())
}

/// A plain grant keeps loopback HTTP (sandboxed code mode, genui, the hub).
#[test]
fn a_plain_grant_still_works_on_loopback() {
    let fake = Arc::new(Fake::default());
    let server = Server::serve(info(), fake.clone()).unwrap();
    let token = server.grant(&id("p1"), "EXP-2");
    Client::connect(&upstream(server.url(), token.as_str()), "t", T).unwrap().call("click", json!({}), T).unwrap();
    assert_eq!(fake.calls.lock().unwrap().as_slice(), ["p1 click"]);
}
