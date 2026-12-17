//! The trust callback for `arc_proto::noise` (feature `arc-proto`): "is the
//! peer's ed25519 key a current, unrevoked device of this user with
//! capability X?", answered from the certificate it presents in its
//! handshake payload (key 2) and this device's [`Registry`].

use arc_proto::noise::HandshakePayload;

use crate::cert::{Caps, DeviceCert};
use crate::registry::Registry;
use crate::Refusal;

/// Checks a peer's handshake payload; `Ok` = the certificate it presented.
pub fn check(registry: &Registry, peer: &HandshakePayload, cap: Caps, now: u64) -> Result<DeviceCert, Refusal> {
    let cert = peer.cert.as_deref().ok_or(Refusal::NoCert)?;
    registry.check_presented(&peer.ed25519_pk, cert, cap, now)
}

/// The callback `Initiator::read_msg2` / `Responder::read_msg3` take.
/// `now` = unix seconds.
pub fn trust(registry: &Registry, cap: Caps, now: u64) -> impl FnOnce(&HandshakePayload) -> bool + '_ {
    move |peer| check(registry, peer, cap, now).is_ok()
}
