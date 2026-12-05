//! Firecracker MMDS V2 over plain HTTP/1.1 (`Connection: close`, one
//! request per connection: MMDS answers with a `Content-Length` body).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use anyhow::{bail, Context as _};

use crate::contract::{MmdsConfig, MMDS_PATH, MMDS_TOKEN_TTL_SECS};

const TIMEOUT: Duration = Duration::from_secs(3);

/// Fetch and parse `/exponential` from the MMDS at `addr`.
pub fn fetch(addr: &str) -> anyhow::Result<MmdsConfig> {
    let token = request(
        addr,
        "PUT",
        "/latest/api/token",
        &[("X-metadata-token-ttl-seconds", &MMDS_TOKEN_TTL_SECS.to_string())],
    )
    .context("MMDS session token")?;
    let body = request(
        addr,
        "GET",
        MMDS_PATH,
        &[("X-metadata-token", token.trim()), ("Accept", "application/json")],
    )
    .context("MMDS /exponential")?;
    MmdsConfig::parse(&body)
}

fn request(addr: &str, method: &str, path: &str, headers: &[(&str, &str)]) -> anyhow::Result<String> {
    let mut stream = TcpStream::connect_timeout(&addr.parse()?, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 0\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    // Firecracker's MMDS stack keeps the connection open after answering
    // (Connection: close or not): read until the head and Content-Length
    // bytes are in, never to EOF.
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if response_complete(&raw) {
            break;
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
    }
    parse_response(&raw)
}

/// The head is in and, with a Content-Length, that many body bytes too.
fn response_complete(raw: &[u8]) -> bool {
    let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&raw[..end]);
    let length = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok())?
    });
    match length {
        Some(length) => raw.len() >= end + 4 + length,
        // No length: only EOF ends the body.
        None => false,
    }
}

/// Status 200 → the body (by `Content-Length` when present), else an error
/// naming the status.
fn parse_response(raw: &[u8]) -> anyhow::Result<String> {
    let text = String::from_utf8_lossy(raw);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        bail!("MMDS sent no HTTP response");
    };
    let mut lines = head.lines();
    let status = lines.next().unwrap_or_default();
    let code = status.split_whitespace().nth(1).unwrap_or_default();
    if code != "200" {
        bail!("MMDS answered {status:?}");
    }
    let length = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok())?
    });
    Ok(match length {
        Some(length) if length <= body.len() => body[..length].to_string(),
        _ => body.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead as _;
    use std::net::TcpListener;

    /// A two-request fake MMDS: hands out a token, then checks it.
    fn fake_mmds(body: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut kept = Vec::new();
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    request.push_str(&line);
                }
                let reply = if request.starts_with("PUT /latest/api/token")
                    && request.contains("X-metadata-token-ttl-seconds: 60")
                {
                    "tok-123".to_string()
                } else if request.starts_with("GET /exponential") && request.contains("X-metadata-token: tok-123") {
                    body.to_string()
                } else {
                    String::new()
                };
                let status = if reply.is_empty() { "401 Unauthorized" } else { "200 OK" };
                let mut stream = stream;
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
                seen.push(request);
                // Like Firecracker's MMDS: the connection stays open.
                kept.push(stream);
            }
            seen
        });
        (addr, handle)
    }

    #[test]
    fn fetches_the_config_with_a_v2_session_token() {
        let (addr, handle) = fake_mmds(
            r#"{"v":1,"install_token":"expi_x","server_url":"http://10.0.2.2:5190","device_name":"Cloud S","cloud_device_id":"id","tier":"s","image_version":"dev"}"#,
        );
        let config = fetch(&addr).unwrap();
        assert_eq!(config.install_token(), Some("expi_x"));
        assert_eq!(config.server_url, "http://10.0.2.2:5190");
        let seen = handle.join().unwrap();
        assert!(seen[1].contains("Accept: application/json"));
    }

    #[test]
    fn a_non_200_is_an_error() {
        assert!(parse_response(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").is_err());
        assert_eq!(parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nokEXTRA").unwrap(), "ok");
        assert!(!response_complete(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nok"));
        assert!(response_complete(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"));
    }
}
