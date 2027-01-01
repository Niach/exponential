//! #EXP-2939: the bus's connections on Windows ([`super`]): loopback TCP on
//! a port the system picks. The file at the bus's path, in the user's own
//! profile, holds `<port> <secret>`; a connection's first line is the
//! secret, and one that says anything else is closed unread.

use std::{
    io::{self, Read as _, Write as _},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::Arc,
    time::Duration,
};

pub type Stream = TcpStream;

/// How long a new connection may take to say the secret.
const ADMIT: Duration = Duration::from_secs(2);

pub struct Listener {
    tcp: TcpListener,
    secret: Arc<str>,
}

pub struct Pending {
    stream: TcpStream,
    secret: Arc<str>,
}

impl Listener {
    pub fn bind(path: &Path) -> io::Result<Self> {
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let secret = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        std::fs::write(path, format!("{} {secret}", tcp.local_addr()?.port()))?;
        Ok(Self { tcp, secret: secret.into() })
    }

    pub fn accept(&self) -> io::Result<Pending> {
        Ok(Pending { stream: self.tcp.accept()?.0, secret: self.secret.clone() })
    }
}

impl Pending {
    pub fn admit(mut self) -> io::Result<Stream> {
        self.stream.set_read_timeout(Some(ADMIT))?;
        let mut said = vec![0; self.secret.len() + 1];
        self.stream.read_exact(&mut said)?;
        // Every byte is compared, however early one differs.
        let wrong = said.iter().zip(self.secret.bytes().chain([b'\n'])).fold(0, |wrong, (a, b)| wrong | (a ^ b));
        if wrong != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "a bus peer without the secret"));
        }
        self.stream.set_read_timeout(None)?;
        self.stream.set_nodelay(true)?;
        Ok(self.stream)
    }
}

pub fn connect(path: &Path, timeout: Duration) -> io::Result<Stream> {
    let text = std::fs::read_to_string(path)?;
    let named = text.trim().split_once(' ').and_then(|(port, secret)| Some((port.parse().ok()?, secret)));
    let (port, secret) = named.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the bus's file is damaged"))?;
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout)?;
    stream.set_nodelay(true)?;
    stream.write_all(format!("{secret}\n").as_bytes())?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_secret_gets_in() {
        let dir = std::env::temp_dir().join(format!("exp-bus-tcp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bus");
        let listener = Listener::bind(&path).unwrap();
        let mut client = connect(&path, ADMIT).unwrap();
        let mut held = listener.accept().unwrap().admit().unwrap();
        client.write_all(b"hi").unwrap();
        let mut said = [0; 2];
        held.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"hi");
        // The port alone, and a wrong secret.
        let port = listener.tcp.local_addr().unwrap().port();
        for said in ["".to_string(), "0".repeat(64) + "\n"] {
            let mut stranger = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            stranger.write_all(said.as_bytes()).unwrap();
            stranger.shutdown(std::net::Shutdown::Write).unwrap();
            assert!(listener.accept().unwrap().admit().is_err());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
