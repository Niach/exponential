//! Encrypted connections, the system's certificates, no exceptions.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use crate::Trouble;

const CONNECT: Duration = Duration::from_secs(10);
/// How long a server may stay silent.
pub const SILENCE: Duration = Duration::from_secs(30);

pub type Stream = StreamOwned<ClientConnection, TcpStream>;

/// What servers are trusted by: the system's list, and a test's own root.
#[derive(Clone, Default)]
pub struct Trust {
    pub extra: Option<CertificateDer<'static>>,
}

impl Trust {
    fn config(&self) -> Result<ClientConfig, Trouble> {
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        roots.add_parsable_certificates(self.extra.clone());
        let builder = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().map_err(|_| Trouble::Server)?;
        Ok(builder.with_root_certificates(roots).with_no_client_auth())
    }

    pub fn connect(&self, host: &str, port: u16) -> Result<Stream, Trouble> {
        let name = ServerName::try_from(host.to_string()).map_err(|_| Trouble::Offline)?;
        let addresses: Vec<_> = (host, port).to_socket_addrs().map_err(|_| Trouble::Offline)?.collect();
        let mut tcp = addresses.iter().find_map(|a| TcpStream::connect_timeout(a, CONNECT).ok()).ok_or(Trouble::Offline)?;
        tcp.set_read_timeout(Some(SILENCE)).and_then(|()| tcp.set_write_timeout(Some(SILENCE))).map_err(|_| Trouble::Offline)?;
        let mut tls = ClientConnection::new(Arc::new(self.config()?), name).map_err(|_| Trouble::Server)?;
        // Before a word is said: a wrong certificate is known as one.
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).map_err(|e| trouble_of(&e))?;
        }
        Ok(StreamOwned::new(tls, tcp))
    }
}

/// What an error of an encrypted connection means.
pub fn trouble_of(e: &io::Error) -> Trouble {
    match e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
        Some(rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented) => Trouble::Certificate,
        Some(_) => Trouble::Server,
        None if e.kind() == io::ErrorKind::InvalidData => Trouble::Server,
        None => Trouble::Offline,
    }
}
