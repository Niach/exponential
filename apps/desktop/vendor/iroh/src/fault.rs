//! Exponential patch (ARC-88): a direct path that loses one direction, for tests.
use std::{
    collections::BTreeSet,
    net::SocketAddr,
    sync::{Mutex, PoisonError},
};

static LOST: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());

/// From now on every endpoint in this process loses what arrives directly
/// from UDP `port`; what is sent to it still gets there.
pub fn lose_direct_from(port: u16) {
    LOST.lock().unwrap_or_else(PoisonError::into_inner).insert(port);
}

/// Undoes [`lose_direct_from`].
pub fn restore_direct_from(port: u16) {
    LOST.lock().unwrap_or_else(PoisonError::into_inner).remove(&port);
}

pub(crate) fn is_lost(from: &SocketAddr) -> bool {
    LOST.lock().unwrap_or_else(PoisonError::into_inner).contains(&from.port())
}
