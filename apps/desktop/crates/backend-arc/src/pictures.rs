//! Loads the ARC's pictures (amendments 34, #ARC-134). What a screen names is
//! not trusted: it may come from a chat, and an agent may have been
//! talked into it. The rules, all of them in this file:
//!
//! - **A file** only on a screen drawn by the tool of an agent on this very
//!   computer ([`Origin::ThisComputer`]): a full local path, no network share.
//!   Only a regular file, checked on the opened handle, at most 10 MB.
//! - **`https`** for every screen but an app's: port 443, no user name in the
//!   address, no cookies, no sign-in, no proxy. Every address the name resolves
//!   to must be public ([`is_public`]), and the connection goes to exactly
//!   those: the name is not looked up again. At most 3 redirects, each checked
//!   the same way. At most 10 MB, counted while reading, and 10 s for
//!   everything.
//! - **Nothing** for an app's screen ([`Origin::App`]): it shows the
//!   descriptions, and nobody is asked here.
//! - Nothing else: no `http`, `file`, `data` or anything relative.
//!
//! Whatever goes wrong is one and the same [`NoPicture`]: "missing", "not
//! allowed" and "not a picture" look alike, also in the log, which names at
//! most the host. What the bytes are is [`arc_display::prepare`]'s to check.

use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::{Component, Path};
use std::time::{Duration, Instant};

use arc_display::prepare::MAX_FILE;
use arc_display::{Load, Loader, NoPicture, Origin};
use reqwest::header::LOCATION;
use reqwest::Url;

/// The redirects followed.
const MAX_REDIRECTS: usize = 3;
/// Loads at the same time. A share that hangs holds up only its own.
const WORKERS: usize = 3;

/// The loader of [`crate::worker`]: a few threads that wait for work.
pub struct Pictures {
    work: flume::Sender<Load>,
}

impl Pictures {
    pub fn start() -> std::io::Result<Self> {
        let (work, waiting) = flume::unbounded::<Load>();
        for i in 0..WORKERS {
            let waiting = waiting.clone();
            std::thread::Builder::new().name(format!("arc-pictures-{i}")).spawn(move || {
                for load in waiting {
                    if load.expired() {
                        continue;
                    }
                    let bytes = fetch(load.src(), load.origin(), load.until(), &Rules::REAL);
                    load.done(bytes);
                }
            })?;
        }
        Ok(Pictures { work })
    }
}

impl Loader for Pictures {
    fn load(&self, load: Load) {
        // Without a worker it is dropped, which answers it.
        let _ = self.work.send(load);
    }
}

/// What the tests replace to reach their own listener; nothing else does.
struct Rules {
    scheme: &'static str,
    port: u16,
    public: fn(IpAddr) -> bool,
    resolve: Resolve,
}

type Resolve = fn(&str, u16) -> std::io::Result<Vec<SocketAddr>>;

impl Rules {
    const REAL: Rules = Rules {
        scheme: "https",
        port: 443,
        public: is_public,
        resolve: |host, port| Ok((host, port).to_socket_addrs()?.collect()),
    };
}

/// The bytes `src` names for a screen from `origin`.
fn fetch(src: &str, origin: Origin, until: Instant, rules: &Rules) -> Result<Vec<u8>, NoPicture> {
    if origin == Origin::App {
        return Err(NoPicture);
    }
    if let Some(url) = web(src, rules) {
        let host = url.host_str().unwrap_or_default().to_string();
        return download(url, until, rules).inspect_err(|_| log::info!("arc: a picture from {host} was not loaded"));
    }
    match origin {
        Origin::ThisComputer => read_file(src),
        Origin::Elsewhere | Origin::App => Err(NoPicture),
    }
    .inspect_err(|_| log::info!("arc: a picture was not loaded"))
}

// ---- files ----

/// A full path on a disk of this computer: no share, no device.
fn local(src: &str) -> Option<&Path> {
    // `//server/share` and `\\server\share`, `\\.\pipe\x`, `\\?\UNC\…`.
    let shared = |c: char| c == '/' || c == '\\';
    if src.contains('\0') || src.chars().take(2).filter(|c| shared(*c)).count() == 2 {
        return None;
    }
    let path = Path::new(src);
    let disk = match path.components().next()? {
        Component::Prefix(p) => matches!(p.kind(), std::path::Prefix::Disk(_)),
        Component::RootDir => cfg!(unix),
        _ => false,
    };
    (disk && path.is_absolute()).then_some(path)
}

fn read_file(src: &str) -> Result<Vec<u8>, NoPicture> {
    let path = local(src).ok_or(NoPicture)?;
    // Looked at first, so a pipe or a device is not even opened, and again
    // once it is open: only that counts.
    if !path.metadata().map_err(|_| NoPicture)?.is_file() {
        return Err(NoPicture);
    }
    let file = open(path).map_err(|_| NoPicture)?;
    let meta = file.metadata().map_err(|_| NoPicture)?;
    if !meta.is_file() || meta.len() > MAX_FILE as u64 {
        return Err(NoPicture);
    }
    let mut bytes = Vec::new();
    // What the length said before doesn't count.
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(|_| NoPicture)?;
    if bytes.len() > MAX_FILE {
        return Err(NoPicture);
    }
    Ok(bytes)
}

fn open(path: &Path) -> std::io::Result<File> {
    let mut how = File::options();
    how.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Never waits for a pipe's other end, never takes a terminal.
        how.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    how.open(path)
}

// ---- https ----

/// `src` as an address we may ask, before its host is looked up.
fn web(src: &str, rules: &Rules) -> Option<Url> {
    let url = Url::parse(src).ok()?;
    let ok = url.scheme() == rules.scheme
        && url.port_or_known_default() == Some(rules.port)
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|h| !h.is_empty());
    ok.then_some(url)
}

/// All of it on this thread, with one time limit over everything.
fn download(url: Url, until: Instant, rules: &Rules) -> Result<Vec<u8>, NoPicture> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| NoPicture)?;
    runtime.block_on(async {
        let all = follow(url, until, rules);
        tokio::time::timeout(left(until)?, all).await.unwrap_or(Err(NoPicture))
    })
}

async fn follow(mut url: Url, until: Instant, rules: &Rules) -> Result<Vec<u8>, NoPicture> {
    for _ in 0..=MAX_REDIRECTS {
        let mut response = ask(&url, until, rules).await?;
        if response.status().is_success() {
            // Counted as it comes, whatever length it says.
            let mut bytes = Vec::new();
            while let Some(more) = response.chunk().await.map_err(|_| NoPicture)? {
                if bytes.len() + more.len() > MAX_FILE {
                    return Err(NoPicture);
                }
                bytes.extend_from_slice(&more);
            }
            return Ok(bytes);
        }
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Err(NoPicture);
        }
        let to = response.headers().get(LOCATION).and_then(|l| l.to_str().ok()).ok_or(NoPicture)?;
        let next = url.join(to).map_err(|_| NoPicture)?;
        url = web(next.as_str(), rules).ok_or(NoPicture)?;
    }
    Err(NoPicture)
}

/// One request, to an address that was checked.
async fn ask(url: &Url, until: Instant, rules: &Rules) -> Result<reqwest::Response, NoPicture> {
    let host = url.host_str().ok_or(NoPicture)?;
    let addresses = addresses(host, until, rules)?;
    let client = exp_http::client()
        // Whatever the environment says, nobody else resolves or connects.
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .https_only(rules.scheme == "https")
        .gzip(false)
        .pool_max_idle_per_host(0)
        .referer(false)
        .user_agent("arc")
        .build()
        .map_err(|_| NoPicture)?;
    let response = client.get(url.clone()).send().await.map_err(|_| NoPicture)?;
    // The connection as it is: to one of those, whatever happened in between.
    if !response.remote_addr().is_some_and(|to| addresses.iter().any(|a| a.ip() == to.ip())) {
        return Err(NoPicture);
    }
    Ok(response)
}

/// What `host` resolves to, if every single one is public.
fn addresses(host: &str, until: Instant, rules: &Rules) -> Result<Vec<SocketAddr>, NoPicture> {
    // A literal needs no lookup (the URL has them in one form: `0x7f.1` is
    // `127.0.0.1` here already).
    let literal = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().ok();
    let found = match literal {
        Some(ip) => vec![SocketAddr::new(ip, rules.port)],
        None => {
            // The system's lookup has no time limit of its own.
            let (tx, rx) = std::sync::mpsc::channel();
            let (name, port, resolve) = (host.to_string(), rules.port, rules.resolve);
            std::thread::Builder::new()
                .name("arc-pictures-dns".into())
                .spawn(move || {
                    let _ = tx.send(resolve(&name, port));
                })
                .map_err(|_| NoPicture)?;
            rx.recv_timeout(left(until)?).map_err(|_| NoPicture)?.map_err(|_| NoPicture)?
        }
    };
    if found.is_empty() || !found.iter().all(|a| (rules.public)(a.ip())) {
        return Err(NoPicture);
    }
    Ok(found)
}

fn left(until: Instant) -> Result<Duration, NoPicture> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(NoPicture);
    }
    Ok(left)
}

/// Whether `ip` is an ordinary address of the internet: not this computer, not
/// the network it is in, nothing reserved. The ranges of the web app's
/// `import/public-address.ts`, and a few it leaves out.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !matches!(
        (a, b, c),
        // This network, private, loopback.
        (0 | 10 | 127, ..)
        // Carrier-grade NAT.
        | (100, 64..=127, _)
        // Link-local, with the cloud's metadata service.
        | (169, 254, _)
        | (172, 16..=31, _)
        | (192, 168, _)
        // IETF assignments, documentation, the old 6to4 relays.
        | (192, 0, 0 | 2)
        | (192, 88, 99)
        | (198, 51, 100)
        | (203, 0, 113)
        // Benchmarks.
        | (198, 18 | 19, _)
        // Multicast, reserved, broadcast.
        | (224..=255, ..)
    )
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let v4 = |hi: u16, lo: u16| {
        let ([a, b], [c, d]) = (hi.to_be_bytes(), lo.to_be_bytes());
        is_public_v4(Ipv4Addr::new(a, b, c, d))
    };
    match s {
        // `::`, `::1`, and `::a.b.c.d` (long out of use).
        [0, 0, 0, 0, 0, 0, ..] => false,
        // ::ffff:a.b.c.d is that IPv4 address.
        [0, 0, 0, 0, 0, 0xffff, hi, lo] => v4(hi, lo),
        // NAT64 with the well-known prefix, and 6to4: the IPv4 address inside.
        [0x64, 0xff9b, 0, 0, 0, 0, hi, lo] => v4(hi, lo),
        [0x2002, hi, lo, ..] => v4(hi, lo),
        // IETF assignments with Teredo (its IPv4 address is scrambled),
        // documentation.
        [0x2001, 0..=0x1ff, ..] | [0x2001, 0xdb8, ..] | [0x3fff, 0..=0xfff, ..] => false,
        // Only 2000::/3 is given out: not NAT64 of a network's own, discard,
        // unique local, link-local, site-local, multicast.
        _ => (0x2000..=0x3fff).contains(&s[0]),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    /// `public-address.test.ts`' lists.
    #[test]
    fn only_addresses_of_the_internet_are_public() {
        for ip in [
            "1.1.1.1", "8.8.8.8", "93.184.216.34", "100.63.255.255", "100.128.0.0", "172.15.255.255", "172.32.0.0",
            "2606:4700:4700::1111", "2a00:1450:4001:82a::200e", "::ffff:8.8.8.8", "64:ff9b::808:808", "2002:0808:0808::",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "0.0.0.0", "10.1.2.3", "100.64.0.1", "100.127.255.254", "127.0.0.1", "127.255.255.255", "169.254.169.254",
            "172.16.0.1", "172.31.255.255", "192.0.0.1", "192.0.2.1", "192.168.1.1", "198.18.0.1", "198.51.100.1",
            "203.0.113.1", "224.0.0.1", "240.0.0.1", "255.255.255.255", "::", "::1", "fe80::1", "febf::1", "fc00::1",
            "fd12:3456::1", "fec0::1", "ff02::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "::ffff:169.254.169.254",
            "::10.0.0.1", "64:ff9b::a00:1", "64:ff9b::127.0.0.1", "2002:0a00:0001::", "2001:db8::1",
            // Not in that list: NAT64 of a network's own, discard, Teredo, a translated address, 6to4's relays,
            // the second documentation range, one that is given to nobody.
            "64:ff9b:1::a00:1", "100::1", "2001:0:a00:1::1", "::ffff:0:10.0.0.1", "192.88.99.1", "198.19.255.255",
            "3fff::1", "4000::1", "::8.8.8.8",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn only_plain_https_addresses() {
        let web = |s: &str| web(s, &Rules::REAL).is_some();
        for ok in ["https://example.com/a.png", "HTTPS://Example.com:443/a", "https://[2606:4700::1111]/x", "https://1.1.1.1/"] {
            assert!(web(ok), "{ok}");
        }
        for bad in [
            "http://example.com/a.png", "https://example.com:8443/a", "https://me@example.com/a", "https://me:pw@example.com/a",
            "https://:pw@example.com/a", "file:///etc/passwd", "data:image/png;base64,iVBORw0KGgo=", "ftp://example.com/a",
            "//example.com/a.png", "/a.png", "a.png", "", "https://", "blob:https://example.com/1",
        ] {
            assert!(!web(bad), "{bad}");
        }
    }

    /// Whatever way a private address is written.
    #[test]
    fn a_private_address_is_never_asked() {
        for url in [
            "https://127.0.0.1/", "https://0x7f.1/", "https://2130706433/", "https://[::1]/", "https://[::ffff:7f00:1]/",
            "https://169.254.169.254/latest/meta-data/", "https://192.168.0.1/", "https://[fd00::1]/", "https://0/",
        ] {
            assert_eq!(fetch(url, Origin::ThisComputer, soon(), &Rules::REAL), Err(NoPicture), "{url}");
        }
    }

    #[test]
    fn a_name_counts_only_if_all_its_addresses_are_public() {
        fn at(list: &[&str]) -> std::io::Result<Vec<SocketAddr>> {
            Ok(list.iter().map(|ip| SocketAddr::new(ip.parse().unwrap(), 443)).collect())
        }
        let rules = |resolve: Resolve| Rules { resolve, ..Rules::REAL };
        let of = |resolve: Resolve| addresses("example.com", soon(), &rules(resolve));
        assert_eq!(of(|_, _| at(&["1.1.1.1", "2606:4700::1"])).unwrap().len(), 2);
        assert!(of(|_, _| at(&["1.1.1.1", "10.0.0.1"])).is_err(), "mixed");
        assert!(of(|_, _| at(&["::1", "1.1.1.1"])).is_err(), "mixed");
        assert!(of(|_, _| at(&[])).is_err());
        assert!(of(|_, _| Err(std::io::Error::other("no such name"))).is_err());
        // A lookup that hangs is given up.
        let slow = rules(|_, _| {
            std::thread::sleep(Duration::from_secs(3));
            at(&["1.1.1.1"])
        });
        let begun = Instant::now();
        assert!(addresses("example.com", begun + Duration::from_millis(100), &slow).is_err());
        assert!(begun.elapsed() < Duration::from_secs(2));
    }

    // ---- against a listener of our own: plain http on its port, and
    // `*.test` names that all lead to it ----

    fn here(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
        match host {
            // As if it were in the local network.
            "inside.test" => Ok(vec![SocketAddr::new([10, 0, 0, 1].into(), port)]),
            _ if host.ends_with(".test") => Ok(vec![SocketAddr::new([127, 0, 0, 1].into(), port)]),
            _ => Err(std::io::Error::other("no such name")),
        }
    }

    fn loopback_only(ip: IpAddr) -> bool {
        ip == IpAddr::from([127, 0, 0, 1])
    }

    /// Answers every request with what `answer` says to its path; the
    /// requests it got.
    fn serve(answer: impl Fn(&str, u16) -> Vec<u8> + Send + 'static) -> (Rules, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = got.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (mut head, mut byte) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let path = head.split(' ').nth(1).unwrap_or_default().to_string();
                log.lock().unwrap().push(head);
                // A client that hangs up early is fine.
                let _ = stream.write_all(&answer(&path, port));
            }
        });
        let rules = Rules {
            scheme: "http",
            port,
            public: loopback_only,
            resolve: here,
        };
        (rules, got)
    }

    fn ok(body: &[u8]) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\nSet-Cookie: a=b\r\n\r\n", body.len()).into_bytes();
        out.extend(body);
        out
    }

    fn moved(to: &str) -> Vec<u8> {
        format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nSet-Cookie: a=b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
    }

    #[test]
    fn a_picture_comes_over_redirects_without_cookies_or_a_proxy() {
        let (rules, got) = serve(|path, port| match path {
            "/a.png" => moved("/b.png"),
            "/b.png" => moved(&format!("http://other.test:{port}/c.png")),
            "/c.png" => ok(b"the picture"),
            _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        });
        let url = |path: &str| format!("http://pictures.test:{}{path}", rules.port);
        assert_eq!(fetch(&url("/a.png"), Origin::Elsewhere, soon(), &rules).unwrap(), b"the picture");
        assert_eq!(fetch(&url("/a.png"), Origin::App, soon(), &rules), Err(NoPicture));
        let heads = got.lock().unwrap().join("\n").to_lowercase();
        assert_eq!(heads.matches("get /").count(), 3);
        for header in ["cookie:", "referer:", "authorization:"] {
            assert!(!heads.contains(header), "{heads}");
        }
        assert!(heads.contains("host: other.test"), "{heads}");
        assert_eq!(fetch(&url("/none"), Origin::Elsewhere, soon(), &rules), Err(NoPicture));
    }

    /// Every hop is checked like the first one, and nothing is asked there.
    #[test]
    fn a_redirect_leads_nowhere_private() {
        for to in [
            "http://inside.test:PORT/x", "http://10.0.0.1:PORT/x", "http://[::1]:PORT/x", "http://127.0.0.1:1/x", "https://pictures.test/x",
            "http://me:pw@pictures.test:PORT/x", "file:///etc/passwd", "http://unknown.example:PORT/x",
        ] {
            let (rules, got) = serve(move |_, port| moved(&to.replace("PORT", &port.to_string())));
            let url = format!("http://pictures.test:{}/a", rules.port);
            assert_eq!(fetch(&url, Origin::Elsewhere, soon(), &rules), Err(NoPicture), "{to}");
            assert_eq!(got.lock().unwrap().len(), 1, "{to}");
        }
        // Round and round.
        let (rules, got) = serve(|_, _| moved("/again"));
        let url = format!("http://pictures.test:{}/a", rules.port);
        assert_eq!(fetch(&url, Origin::Elsewhere, soon(), &rules), Err(NoPicture));
        assert_eq!(got.lock().unwrap().len(), 1 + MAX_REDIRECTS);
    }

    /// The address that was checked is the one that is asked: the name is
    /// looked up once per hop, by us.
    #[test]
    fn the_name_is_looked_up_once() {
        static OWN: AtomicUsize = AtomicUsize::new(0);
        let (rules, _) = serve(|_, _| ok(b"x"));
        let rules = Rules {
            // Public first, then the local network: only the first counts.
            resolve: |_, port| match OWN.fetch_add(1, Ordering::SeqCst) {
                0 => Ok(vec![SocketAddr::new([127, 0, 0, 1].into(), port)]),
                _ => Ok(vec![SocketAddr::new([10, 0, 0, 1].into(), port)]),
            },
            ..rules
        };
        let url = format!("http://rebinds.test:{}/a", rules.port);
        assert_eq!(fetch(&url, Origin::Elsewhere, soon(), &rules).unwrap(), b"x");
        assert_eq!(OWN.load(Ordering::SeqCst), 1);
        assert_eq!(fetch(&url, Origin::Elsewhere, soon(), &rules), Err(NoPicture));
    }

    /// More than 10 MB, said or not.
    #[test]
    fn a_body_is_counted_while_it_is_read() {
        let (rules, _) = serve(|path, _| match path {
            "/says" => ok(&vec![7; MAX_FILE + 1]),
            "/fits" => ok(&vec![7; MAX_FILE]),
            // No length: until the connection closes.
            _ => [&b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"[..], &vec![7; MAX_FILE + 1]].concat(),
        });
        let get = |path: &str| fetch(&format!("http://pictures.test:{}{path}", rules.port), Origin::Elsewhere, soon(), &rules);
        assert_eq!(get("/fits").unwrap().len(), MAX_FILE);
        assert_eq!(get("/says"), Err(NoPicture));
        assert_eq!(get("/more"), Err(NoPicture));
    }

    /// A server that says a little now and then doesn't get more than the time
    /// there is for everything.
    #[test]
    fn a_slow_server_is_given_up() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
            while stream.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let rules = Rules {
            scheme: "http",
            port,
            public: loopback_only,
            resolve: here,
        };
        let begun = Instant::now();
        let got = fetch(&format!("http://slow.test:{port}/a"), Origin::Elsewhere, begun + Duration::from_millis(600), &rules);
        assert_eq!(got, Err(NoPicture));
        assert!(begun.elapsed() < Duration::from_secs(4), "{:?}", begun.elapsed());
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("arc-pictures-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_only_for_a_screen_drawn_here() {
        let dir = dir("files");
        let file = dir.join("a.png");
        std::fs::write(&file, b"bytes").unwrap();
        let src = file.to_str().unwrap();
        let get = |src: &str, origin| fetch(src, origin, soon(), &Rules::REAL);
        assert_eq!(get(src, Origin::ThisComputer).unwrap(), b"bytes");
        assert_eq!(get(src, Origin::Elsewhere), Err(NoPicture));
        assert_eq!(get(src, Origin::App), Err(NoPicture));
        // Missing, no regular file, too large: all the same.
        assert_eq!(get(dir.join("b.png").to_str().unwrap(), Origin::ThisComputer), Err(NoPicture));
        assert_eq!(get(dir.to_str().unwrap(), Origin::ThisComputer), Err(NoPicture));
        let large = dir.join("large");
        File::create(&large).unwrap().set_len(MAX_FILE as u64 + 1).unwrap();
        assert_eq!(get(large.to_str().unwrap(), Origin::ThisComputer), Err(NoPicture));
        assert_eq!(get(&format!("file://{src}"), Origin::ThisComputer), Err(NoPicture));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_shares_and_nothing_relative() {
        for bad in [
            "//server/share/a.png", r"\\server\share\a.png", r"\\.\pipe\a", r"\\?\UNC\server\share\a.png", r"\\?\C:\a.png",
            "a.png", "./a.png", "../a.png", "~/a.png", "", "/a\0.png", "C:a.png",
        ] {
            assert!(local(bad).is_none(), "{bad}");
        }
        assert_eq!(local("/tmp/a.png").is_some(), cfg!(unix));
        assert_eq!(local(r"C:\a.png").is_some(), cfg!(windows));
    }

    /// Nothing that isn't a regular file, and none of them holds it up.
    #[cfg(unix)]
    #[test]
    fn no_devices_pipes_or_sockets() {
        let dir = dir("special");
        let pipe = dir.join("pipe");
        let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let link = dir.join("link");
        std::os::unix::fs::symlink(&pipe, &link).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(dir.join("socket")).unwrap();
        for special in [pipe.clone(), link, dir.join("socket"), "/dev/zero".into(), "/dev/tty".into()] {
            assert_eq!(read_file(special.to_str().unwrap()), Err(NoPicture), "{special:?}");
        }
        // Were it swapped for a pipe in between, opening it wouldn't wait.
        assert!(!open(&pipe).unwrap().metadata().unwrap().is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The loader itself, with the display it works for.
    #[test]
    fn the_loader_answers_from_its_own_threads() {
        let dir = dir("loader");
        let file = dir.join("a.png");
        let png = {
            let picture = image::RgbImage::from_pixel(9, 9, image::Rgb([200, 10, 10]));
            let mut out = std::io::Cursor::new(Vec::new());
            picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        std::fs::write(&file, png).unwrap();
        let arc = [1; 32];
        let shown = |origin| {
            let surface = serde_json::from_value(serde_json::json!({ "version": "1.0", "root": {
                "id": "p", "component": "Image", "props": { "src": file.to_str().unwrap(), "alt": "Red" }, "style": { "width": 50, "height": 50 } } }));
            let mut d = arc_display::Display::new(None);
            d.set_loader(Box::new(Pictures::start().unwrap()));
            d.established_with(arc, true);
            d.show_from(surface.unwrap(), origin, &[arc]).unwrap();
            let begun = Instant::now();
            loop {
                if let Some((_, messages)) = d.tick().pop() {
                    let m = eui_micro::wire::decode(&messages[0]).unwrap();
                    return format!("{:?}", m.patches[0].ops);
                }
                assert!(begun.elapsed() < Duration::from_secs(9));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(shown(Origin::ThisComputer).contains("Image {"));
        assert!(shown(Origin::Elsewhere).contains("text: \"Red\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
