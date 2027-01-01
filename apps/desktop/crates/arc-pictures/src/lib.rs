//! Loads the ARC's pictures from the web (amendments 34, #ARC-134), for
//! whoever lays out its screen: the computer, or the phone for an assistant
//! behind the bridge. What a screen names is not trusted. The rules, all of
//! them in this file:
//!
//! - Only `https`: port 443, no user name in the address, no cookies, no
//!   sign-in, no proxy. Every address the name resolves to must be public
//!   ([`is_public`]), and the connection goes to exactly those: the name is not
//!   looked up again. At most 3 redirects, each checked the same way. The
//!   host's most bytes, counted while reading, and one time limit for
//!   everything.
//! - Nothing else: no `http`, `file`, `data` or anything relative.
//! - A host can't change any of that. It brings its limits, its root
//!   certificates and when to stop.
//! - Pictures from a chat load only when switched on ([`Switch`]).
//!
//! Whatever goes wrong is one and the same [`NoPicture`], and nothing is logged
//! here: the address is nobody's business but its owner's.

pub mod choice;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_display::{Limits, Load, Loader, NoPicture};
use reqwest::header::LOCATION;
use reqwest::Url;
use rustls::RootCertStore;

/// The redirects followed.
const MAX_REDIRECTS: usize = 3;
/// How often a running load looks whether it is still wanted.
const LOOK: Duration = Duration::from_millis(50);

/// "Load pictures from the web": whether a screen from a chat may
/// ([`arc_display::Origin::Elsewhere`]). Off until somebody says otherwise; its
/// clones are the same switch.
#[derive(Clone, Debug, Default)]
pub struct Switch(Arc<AtomicBool>);

impl Switch {
    pub fn on(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Takes effect at once, if the host also stops what runs (`stop` of
    /// [`Web::get`]).
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::SeqCst);
    }
}

/// A [`Loader`] of a few threads that wait for work.
pub struct Workers {
    work: flume::Sender<Load>,
    limits: Limits,
}

impl Workers {
    /// `count` loads at the same time, each answered with what `fetch` has for
    /// it. One that nobody waits for any more isn't begun.
    pub fn start(count: usize, limits: Limits, fetch: impl Fn(&Load) -> Result<Vec<u8>, NoPicture> + Send + Sync + 'static) -> std::io::Result<Self> {
        let (work, waiting) = flume::unbounded::<Load>();
        let fetch = Arc::new(fetch);
        for i in 0..count {
            let (waiting, fetch) = (waiting.clone(), fetch.clone());
            std::thread::Builder::new().name(format!("arc-pictures-{i}")).spawn(move || {
                for load in waiting {
                    if load.expired() {
                        continue;
                    }
                    let bytes = fetch(&load);
                    load.done(bytes);
                }
            })?;
        }
        Ok(Workers { work, limits })
    }
}

impl Loader for Workers {
    fn load(&self, load: Load) {
        // Without a worker it is dropped, which answers it.
        let _ = self.work.send(load);
    }

    fn limits(&self) -> Limits {
        self.limits
    }
}

/// How one host loads.
#[derive(Clone)]
pub struct Web {
    max_file: usize,
    roots: Option<RootCertStore>,
}

impl Web {
    /// Files up to `max_file` bytes, and the system's root certificates.
    pub fn new(max_file: usize) -> Self {
        Web { max_file, roots: None }
    }

    /// Only these root certificates.
    pub fn with_roots(mut self, roots: RootCertStore) -> Self {
        self.roots = Some(roots);
        self
    }

    /// The bytes at `src`, on this thread, until `until` or until `stop` says
    /// so, whatever comes first.
    pub fn get(&self, src: &str, until: Instant, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, NoPicture> {
        self.get_by(src, until, stop, &Rules::REAL)
    }

    fn get_by(&self, src: &str, until: Instant, stop: &dyn Fn() -> bool, rules: &Rules) -> Result<Vec<u8>, NoPicture> {
        let url = web(src, rules).ok_or(NoPicture)?;
        Job { web: self, until, stop, rules }.download(url)
    }
}

/// The host `src` names, if it is an address [`Web::get`] would ask.
pub fn host(src: &str) -> Option<String> {
    web(src, &Rules::REAL).and_then(|url| url.host_str().map(str::to_string))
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

/// One load.
struct Job<'a> {
    web: &'a Web,
    until: Instant,
    stop: &'a dyn Fn() -> bool,
    rules: &'a Rules,
}

impl Job<'_> {
    /// All of it on this thread, with one time limit over everything.
    fn download(&self, url: Url) -> Result<Vec<u8>, NoPicture> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| NoPicture)?;
        let left = left(self.until)?;
        let all = runtime.block_on(async {
            tokio::select! {
                biased;
                () = self.stopped() => Err(NoPicture),
                all = tokio::time::timeout(left, self.follow(url)) => all.unwrap_or(Err(NoPicture)),
            }
        });
        // Dropped here, not waited for.
        runtime.shutdown_background();
        all
    }

    async fn stopped(&self) {
        while !(self.stop)() {
            tokio::time::sleep(LOOK).await;
        }
    }

    async fn follow(&self, mut url: Url) -> Result<Vec<u8>, NoPicture> {
        for _ in 0..=MAX_REDIRECTS {
            let mut response = self.ask(&url).await?;
            if response.status().is_success() {
                // Counted as it comes, whatever length it says.
                let mut bytes = Vec::new();
                while let Some(more) = response.chunk().await.map_err(|_| NoPicture)? {
                    if bytes.len() + more.len() > self.web.max_file {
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
            url = web(next.as_str(), self.rules).ok_or(NoPicture)?;
        }
        Err(NoPicture)
    }

    /// One request, to an address that was checked.
    async fn ask(&self, url: &Url) -> Result<reqwest::Response, NoPicture> {
        let host = url.host_str().ok_or(NoPicture)?;
        if (self.stop)() {
            return Err(NoPicture);
        }
        let addresses = addresses(host, self.until, self.rules)?;
        // The lookup holds this thread: nothing else had a look meanwhile.
        if (self.stop)() {
            return Err(NoPicture);
        }
        let mut client = exp_http::client()
            // Whatever the environment says, nobody else resolves or connects.
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host, &addresses)
            .https_only(self.rules.scheme == "https")
            .gzip(false)
            .pool_max_idle_per_host(0)
            .referer(false)
            .user_agent("arc");
        if let Some(roots) = &self.web.roots {
            client = client.tls_backend_preconfigured(tls(roots.clone())?);
        }
        let client = client.build().map_err(|_| NoPicture)?;
        let response = client.get(url.clone()).send().await.map_err(|_| NoPicture)?;
        // The connection as it is: to one of those, whatever happened in between.
        if !response.remote_addr().is_some_and(|to| addresses.iter().any(|a| a.ip() == to.ip())) {
            return Err(NoPicture);
        }
        Ok(response)
    }
}

/// The usual checks, with `roots` instead of the system's.
fn tls(roots: RootCertStore) -> Result<rustls::ClientConfig, NoPicture> {
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    Ok(rustls::ClientConfig::builder_with_provider(ring)
        .with_safe_default_protocol_versions()
        .map_err(|_| NoPicture)?
        .with_root_certificates(roots)
        .with_no_client_auth())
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
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;

    use arc_display::prepare::MAX_FILE;
    use arc_display::Origin;

    use super::*;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    /// As on the computer, with nothing to stop it.
    fn fetch(src: &str, origin: Origin, until: Instant, rules: &Rules) -> Result<Vec<u8>, NoPicture> {
        if origin == Origin::App {
            return Err(NoPicture);
        }
        Web::new(MAX_FILE).get_by(src, until, &|| false, rules)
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

    #[test]
    fn a_host_with_less_room_takes_less() {
        let (rules, _) = serve(|_, _| ok(&[7; 1001]));
        let url = format!("http://pictures.test:{}/a", rules.port);
        assert!(Web::new(1000).get_by(&url, soon(), &|| false, &rules).is_err());
        assert_eq!(Web::new(1001).get_by(&url, soon(), &|| false, &rules).unwrap().len(), 1001);
    }

    /// Before it begins: not even a lookup. While it runs: soon.
    #[test]
    fn it_stops_when_it_is_told_to() {
        static LOOKED_UP: AtomicUsize = AtomicUsize::new(0);
        static STOP: AtomicBool = AtomicBool::new(false);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                count.fetch_add(1, Ordering::SeqCst);
                // Says nothing, and keeps the line open.
                std::mem::forget(stream);
            }
        });
        let mut rules = Rules {
            scheme: "http",
            port,
            public: loopback_only,
            resolve: |host, port| {
                LOOKED_UP.fetch_add(1, Ordering::SeqCst);
                here(host, port)
            },
        };
        let (web, url) = (Web::new(MAX_FILE), format!("http://pictures.test:{port}/a"));
        assert!(web.get_by(&url, soon(), &|| true, &rules).is_err());
        assert_eq!((LOOKED_UP.load(Ordering::SeqCst), asked.load(Ordering::SeqCst)), (0, 0));

        let begun = Instant::now();
        let stop = || begun.elapsed() > Duration::from_millis(300);
        assert!(web.get_by(&url, soon(), &stop, &rules).is_err());
        assert!(begun.elapsed() < Duration::from_secs(3), "{:?}", begun.elapsed());
        assert_eq!((LOOKED_UP.load(Ordering::SeqCst), asked.load(Ordering::SeqCst)), (1, 1));

        // During the lookup: nobody is asked after it.
        rules.resolve = |host, port| {
            STOP.store(true, Ordering::SeqCst);
            here(host, port)
        };
        assert!(web.get_by(&url, soon(), &|| STOP.load(Ordering::SeqCst), &rules).is_err());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_a_web_address_has_a_host() {
        assert_eq!(host("https://Example.com/a.png").as_deref(), Some("example.com"));
        for none in ["http://example.com/a", "/a.png", "data:image/png;base64,iVBORw0KGgo=", "https://me@example.com/a"] {
            assert_eq!(host(none), None);
        }
    }

    #[test]
    fn the_switch_is_off_until_told() {
        let switch = Switch::default();
        let same = switch.clone();
        assert!(!switch.on());
        same.set(true);
        assert!(switch.on());
        same.set(false);
        assert!(!switch.on());
    }

    /// Without a root certificate nobody is believed, and a client with its own
    /// ones is built at all.
    #[test]
    fn with_roots_of_its_own() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let rules = Rules {
            port: listener.local_addr().unwrap().port(),
            public: loopback_only,
            resolve: here,
            ..Rules::REAL
        };
        let hello = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut first = [0u8; 1];
            stream.read_exact(&mut first).unwrap();
            first[0]
        });
        let web = Web::new(MAX_FILE).with_roots(RootCertStore::empty());
        assert!(web.get_by(&format!("https://pictures.test:{}/a", rules.port), soon(), &|| false, &rules).is_err());
        assert_eq!(hello.join().unwrap(), 0x16, "it began with TLS");
    }
}
