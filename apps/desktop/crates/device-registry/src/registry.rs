//! One user's device list: certificates, revocations and presence, as every
//! device holds it. Pure: no I/O, the caller passes the time.
//!
//! The rules (enet-core `install_trust`'s, applied to devices):
//! - The list GROWS only by a certificate this device verifies itself
//!   against the user key; nothing served or unsigned adds a device.
//! - It SHRINKS by a revocation signed by the user key, and a revocation is
//!   sticky: once seen it is kept forever, and losing the record that
//!   carried it (a last-writer-wins overwrite) changes nothing.
//! - Only a certificate the user key signs AFTER the revocation
//!   (`issued_at > revoked_at`) brings the device back (#ARC-18: scanning a
//!   forgotten ARC's QR pairs it again). Older certificates, including the
//!   one the device still carries, stay refused; a newer revocation revokes
//!   it again. So every device reaches the same verdict whatever order the
//!   records arrive in.
//! - A newer certificate for the same device (by `issued_at`) replaces the
//!   older one: that is how capabilities or the name change.

use std::collections::BTreeMap;

use crate::cert::{Caps, DeviceCert, Revocation};
use crate::{hex, DeviceKey, Error, Refusal, UserId};

/// Record keys of the registry space.
pub const CERT_PREFIX: &str = "cert/";
pub const REVOKED_PREFIX: &str = "revoked/";
pub const SEEN_PREFIX: &str = "seen/";

/// A device announced itself: when, and where to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    /// Unix milliseconds, the device's own clock.
    pub seen_ms: u64,
    /// Its `enet1…` ticket (may be empty).
    pub ticket: String,
}

impl Presence {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.seen_ms.to_le_bytes().to_vec();
        b.extend_from_slice(self.ticket.as_bytes());
        b
    }

    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        if b.len() < 8 {
            return Err(Error::Malformed("presence"));
        }
        Ok(Presence {
            seen_ms: u64::from_le_bytes(b[..8].try_into().expect("8")),
            ticket: std::str::from_utf8(&b[8..])
                .map_err(|_| Error::Malformed("presence ticket"))?
                .to_string(),
        })
    }
}

/// Where a device stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Current,
    Expired,
    Revoked { at: u64 },
}

/// One row of [`Registry::devices`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceEntry {
    pub cert: DeviceCert,
    pub status: Status,
    pub presence: Option<Presence>,
}

/// What applying something changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Nothing new (already held, older, or about a revoked device).
    None,
    /// A device joined the list.
    Added(DeviceKey),
    /// A device's certificate was replaced by a newer one.
    Updated(DeviceKey),
    Revoked(DeviceKey),
    Presence(DeviceKey),
}

#[derive(Debug, Clone)]
pub struct Registry {
    user: UserId,
    certs: BTreeMap<DeviceKey, DeviceCert>,
    revoked: BTreeMap<DeviceKey, Revocation>,
    presence: BTreeMap<DeviceKey, Presence>,
}

impl Registry {
    pub fn new(user: UserId) -> Self {
        Registry {
            user,
            certs: BTreeMap::new(),
            revoked: BTreeMap::new(),
            presence: BTreeMap::new(),
        }
    }

    pub fn user(&self) -> UserId {
        self.user
    }

    /// Is a certificate issued at `issued_at` for `device` revoked?
    fn revoked_at_or_after(&self, device: &DeviceKey, issued_at: u64) -> bool {
        self.revoked.get(device).is_some_and(|r| r.revoked_at >= issued_at)
    }

    /// Adds a verified certificate (see the module rules).
    pub fn add_cert(&mut self, cert: DeviceCert) -> Result<Change, Error> {
        if cert.user != self.user {
            return Err(Error::OtherUser);
        }
        if self.revoked_at_or_after(&cert.device, cert.issued_at) {
            return Ok(Change::None);
        }
        let device = cert.device;
        match self.certs.get(&device) {
            // Brought back after a revocation.
            Some(_) if self.is_revoked(&device) => {
                self.certs.insert(device, cert);
                Ok(Change::Added(device))
            }
            None => {
                self.certs.insert(device, cert);
                Ok(Change::Added(device))
            }
            Some(held) if (cert.issued_at, cert.encode()) > (held.issued_at, held.encode()) => {
                self.certs.insert(device, cert);
                Ok(Change::Updated(device))
            }
            Some(_) => Ok(Change::None),
        }
    }

    pub fn add_cert_bytes(&mut self, b: &[u8]) -> Result<Change, Error> {
        self.add_cert(DeviceCert::decode(b)?)
    }

    /// Adds a verified revocation; sticky.
    pub fn add_revocation(&mut self, r: Revocation) -> Result<Change, Error> {
        if r.user != self.user {
            return Err(Error::OtherUser);
        }
        if self
            .revoked
            .get(&r.device)
            .is_some_and(|held| held.revoked_at >= r.revoked_at)
        {
            return Ok(Change::None);
        }
        let device = r.device;
        self.revoked.insert(device, r);
        if !self.is_revoked(&device) {
            // Older than the device's current certificate: kept, no effect.
            return Ok(Change::None);
        }
        self.presence.remove(&device);
        Ok(Change::Revoked(device))
    }

    pub fn add_revocation_bytes(&mut self, b: &[u8]) -> Result<Change, Error> {
        self.add_revocation(Revocation::decode(b)?)
    }

    /// Revoked, and not brought back by a newer certificate.
    pub fn is_revoked(&self, device: &DeviceKey) -> bool {
        self.revoked_at_or_after(device, self.certs.get(device).map_or(0, |c| c.issued_at))
    }

    /// When `device` was last revoked, if ever (also when a newer
    /// certificate brought it back): a new certificate must be issued
    /// after it.
    pub fn revoked_at(&self, device: &DeviceKey) -> Option<u64> {
        self.revoked.get(device).map(|r| r.revoked_at)
    }

    pub fn cert(&self, device: &DeviceKey) -> Option<&DeviceCert> {
        self.certs.get(device)
    }

    /// Is `device` a current, unrevoked device of this user with `cap`?
    pub fn check(&self, device: &DeviceKey, cap: Caps, now: u64) -> Result<&DeviceCert, Refusal> {
        if self.is_revoked(device) {
            return Err(Refusal::Revoked);
        }
        let cert = self.certs.get(device).ok_or(Refusal::Unknown)?;
        check_cert(cert, cap, now)?;
        Ok(cert)
    }

    /// The handshake path: `device` presents `cert` (bytes off the wire).
    /// Accepts a certificate this registry has not seen yet as long as the
    /// user key signed it, it is for `device` and `device` is not revoked;
    /// the caller may [`Registry::add_cert`] it afterwards.
    pub fn check_presented(&self, device: &DeviceKey, cert: &[u8], cap: Caps, now: u64) -> Result<DeviceCert, Refusal> {
        let cert = DeviceCert::decode(cert).map_err(|e| Refusal::BadCert(Box::new(e)))?;
        if cert.user != self.user {
            return Err(Refusal::OtherUser);
        }
        if &cert.device != device {
            return Err(Refusal::KeyMismatch);
        }
        // A newer cert held here (say, with a capability taken away) wins
        // over an older one the device still carries.
        let held = self.certs.get(device);
        let cert = match held {
            Some(held) if held.issued_at > cert.issued_at => held.clone(),
            _ => cert,
        };
        // Only a certificate this registry holds brings a revoked device
        // back, never one the device merely shows (it may be future-dated).
        if self.is_revoked(device) || (held.is_none() && self.revoked.contains_key(device)) {
            return Err(Refusal::Revoked);
        }
        check_cert(&cert, cap, now)?;
        Ok(cert)
    }

    /// Every device ever certified, revoked ones included, by key.
    pub fn devices(&self, now: u64) -> Vec<DeviceEntry> {
        self.certs
            .values()
            .map(|cert| DeviceEntry {
                status: match self.revoked.get(&cert.device) {
                    Some(r) if r.revoked_at >= cert.issued_at => Status::Revoked { at: r.revoked_at },
                    _ if !cert.is_live(now) => Status::Expired,
                    _ => Status::Current,
                },
                presence: self.presence.get(&cert.device).cloned(),
                cert: cert.clone(),
            })
            .collect()
    }

    /// The keys of the current devices.
    pub fn current(&self, now: u64) -> Vec<DeviceKey> {
        self.certs
            .values()
            .filter(|c| !self.is_revoked(&c.device) && c.is_live(now))
            .map(|c| c.device)
            .collect()
    }

    /// Every revocation held, also those a newer certificate overrode.
    pub fn revocations(&self) -> impl Iterator<Item = &Revocation> {
        self.revoked.values()
    }

    /// The revocations in force (what an ARC, which keeps them for good,
    /// is told).
    pub fn effective_revocations(&self) -> impl Iterator<Item = &Revocation> {
        self.revoked.values().filter(|r| self.is_revoked(&r.device))
    }

    pub fn certs(&self) -> impl Iterator<Item = &DeviceCert> {
        self.certs.values()
    }

    /// Takes a device's announcement: only from the device itself, and only
    /// while it is current; an older one than held is ignored.
    pub fn set_presence(&mut self, device: DeviceKey, p: Presence, now: u64) -> Result<Change, Refusal> {
        self.check(&device, Caps::NONE, now)?;
        if self.presence.get(&device).is_some_and(|held| held.seen_ms >= p.seen_ms) {
            return Ok(Change::None);
        }
        self.presence.insert(device, p);
        Ok(Change::Presence(device))
    }

    pub fn presence(&self, device: &DeviceKey) -> Option<&Presence> {
        self.presence.get(device)
    }

    // ── the records space ─────────────────────────────────────────────────

    /// Applies one record of the space: `key`, `value` and the record's
    /// signing author (its eNet endpoint id). Certificates and revocations
    /// verify on their own whoever wrote them; presence only from its device.
    pub fn apply_record(&mut self, key: &str, value: &[u8], author: &DeviceKey, now: u64) -> Result<Change, Error> {
        if let Some(k) = key.strip_prefix(CERT_PREFIX) {
            let cert = DeviceCert::decode(value)?;
            if hex(&cert.device) != k {
                return Err(Error::Malformed("record key"));
            }
            self.add_cert(cert)
        } else if let Some(k) = key.strip_prefix(REVOKED_PREFIX) {
            let r = Revocation::decode(value)?;
            if hex(&r.device) != k {
                return Err(Error::Malformed("record key"));
            }
            self.add_revocation(r)
        } else if let Some(k) = key.strip_prefix(SEEN_PREFIX) {
            if hex(author) != k {
                return Err(Error::Malformed("presence by another device"));
            }
            self.set_presence(*author, Presence::decode(value)?, now)
                .map_err(Error::Refused)
        } else {
            Ok(Change::None)
        }
    }

    /// The signed records every device republishes: certificates and
    /// revocations, `(key, value)`.
    pub fn records(&self) -> Vec<(String, Vec<u8>)> {
        let certs = self
            .certs
            .values()
            .filter(|c| !self.is_revoked(&c.device))
            .map(|c| (cert_key(&c.device), c.encode()));
        let revs = self.revoked.values().map(|r| (revoked_key(&r.device), r.encode()));
        certs.chain(revs).collect()
    }

    // ── persistence ───────────────────────────────────────────────────────

    /// The list as bytes: `user [32]`, then `tag u8 (1 cert, 2 revocation) |
    /// len u16 LE | bytes` per entry. Presence is not kept.
    pub fn export(&self) -> Vec<u8> {
        let mut b = self.user.0.to_vec();
        let entries = self
            .certs
            .values()
            .map(|c| (1u8, c.encode()))
            .chain(self.revoked.values().map(|r| (2u8, r.encode())));
        for (tag, e) in entries {
            b.push(tag);
            b.extend_from_slice(&(e.len() as u16).to_le_bytes());
            b.extend_from_slice(&e);
        }
        b
    }

    /// Reads [`Registry::export`] back, verifying every entry again.
    pub fn import(b: &[u8]) -> Result<Self, Error> {
        let user: [u8; 32] = b.get(..32).ok_or(Error::Malformed("registry"))?.try_into().expect("32");
        let mut reg = Registry::new(UserId(user));
        let mut rest = &b[32..];
        while !rest.is_empty() {
            if rest.len() < 3 {
                return Err(Error::Malformed("registry entry"));
            }
            let len = u16::from_le_bytes([rest[1], rest[2]]) as usize;
            let e = rest.get(3..3 + len).ok_or(Error::Malformed("registry entry"))?;
            match rest[0] {
                1 => reg.add_cert_bytes(e)?,
                2 => reg.add_revocation_bytes(e)?,
                _ => return Err(Error::Malformed("registry tag")),
            };
            rest = &rest[3 + len..];
        }
        Ok(reg)
    }
}

fn check_cert(cert: &DeviceCert, cap: Caps, now: u64) -> Result<(), Refusal> {
    if !cert.is_live(now) {
        return Err(Refusal::Expired);
    }
    if !cert.caps.contains(cap) {
        return Err(Refusal::MissingCap);
    }
    Ok(())
}

pub fn cert_key(device: &DeviceKey) -> String {
    format!("{CERT_PREFIX}{}", hex(device))
}

pub fn revoked_key(device: &DeviceKey) -> String {
    format!("{REVOKED_PREFIX}{}", hex(device))
}

pub fn seen_key(device: &DeviceKey) -> String {
    format!("{SEEN_PREFIX}{}", hex(device))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cert::{CertRequest, DeviceKind};
    use crate::pair::Approver;
    use crate::words::Seed;

    fn key(n: u8) -> DeviceKey {
        ed25519_dalek::SigningKey::from_bytes(&[n; 32])
            .verifying_key()
            .to_bytes()
    }

    fn setup() -> (Approver, Registry, DeviceCert) {
        let a = Approver::new(Seed::from_bytes([9; 32]).user_key());
        let reg = Registry::new(a.user());
        let req = CertRequest {
            device: key(1),
            kind: DeviceKind::Remote,
            caps: Caps::REMOTE,
            name: "ARC".into(),
        };
        let cert = a.certify(&req, 100, Some(1000)).unwrap();
        (a, reg, cert)
    }

    #[test]
    fn grows_by_signature_shrinks_for_good() {
        let (a, mut reg, cert) = setup();
        assert_eq!(reg.check(&key(1), Caps::NONE, 200), Err(Refusal::Unknown));
        assert_eq!(reg.add_cert(cert.clone()).unwrap(), Change::Added(key(1)));
        assert!(reg.check(&key(1), Caps::REMOTE, 200).is_ok());
        assert_eq!(reg.check(&key(1), Caps::RUNNER, 200), Err(Refusal::MissingCap));
        assert_eq!(reg.check(&key(1), Caps::NONE, 1000), Err(Refusal::Expired));

        // Another user's certificate never gets in.
        let other = Approver::new(Seed::from_bytes([8; 32]).user_key());
        let foreign = other
            .certify(
                &CertRequest {
                    device: key(2),
                    kind: DeviceKind::Phone,
                    caps: Caps::NONE,
                    name: String::new(),
                },
                1,
                None,
            )
            .unwrap();
        assert_eq!(reg.add_cert(foreign.clone()), Err(Error::OtherUser));
        assert_eq!(
            reg.check_presented(&key(2), &foreign.encode(), Caps::NONE, 2),
            Err(Refusal::OtherUser)
        );

        // Revoked: sticky, a certificate from before (or at) the revocation
        // does not bring it back, the one the device carries included.
        let rev = a.revoke(&key(1), 300);
        assert_eq!(reg.add_revocation(rev.clone()).unwrap(), Change::Revoked(key(1)));
        let at = |t| {
            a.certify(
                &CertRequest {
                    device: key(1),
                    kind: DeviceKind::Remote,
                    caps: Caps::REMOTE,
                    name: "ARC".into(),
                },
                t,
                None,
            )
            .unwrap()
        };
        assert_eq!(reg.add_cert(at(300)).unwrap(), Change::None);
        assert_eq!(reg.check(&key(1), Caps::NONE, 500), Err(Refusal::Revoked));
        assert_eq!(
            reg.check_presented(&key(1), &cert.encode(), Caps::NONE, 200),
            Err(Refusal::Revoked)
        );
        assert_eq!(reg.devices(500)[0].status, Status::Revoked { at: 300 });
        assert_eq!(reg.revocations().count(), 1);
        assert_eq!(reg.effective_revocations().count(), 1);

        // A record overwriting the revocation with garbage changes nothing.
        assert!(reg.apply_record(&revoked_key(&key(1)), b"junk", &key(1), 500).is_err());
        assert!(reg.is_revoked(&key(1)));

        // Persistence keeps both.
        let back = Registry::import(&reg.export()).unwrap();
        assert!(back.is_revoked(&key(1)));
        assert_eq!(back.cert(&key(1)), Some(&cert));
    }

    /// #ARC-18: scanning a forgotten ARC's QR certifies it again; a
    /// certificate issued after the revocation brings it back, on every
    /// device, in any order.
    #[test]
    fn a_newer_certificate_brings_a_device_back() {
        let (a, _, cert) = setup();
        let rev = a.revoke(&key(1), 300);
        let again = a
            .certify(
                &CertRequest {
                    device: key(1),
                    kind: DeviceKind::Remote,
                    caps: Caps::REMOTE,
                    name: "ARC".into(),
                },
                301,
                None,
            )
            .unwrap();
        let orders: [&[u8]; 3] = [b"cra", b"rca", b"acr"];
        for order in orders {
            let mut reg = Registry::new(a.user());
            for step in order {
                let _ = match step {
                    b'c' => reg.add_cert(cert.clone()).unwrap(),
                    b'r' => reg.add_revocation(rev.clone()).unwrap(),
                    _ => reg.add_cert(again.clone()).unwrap(),
                };
            }
            let what = std::str::from_utf8(order).unwrap();
            assert!(!reg.is_revoked(&key(1)), "{what}");
            assert_eq!(reg.revoked_at(&key(1)), Some(300), "{what}");
            assert_eq!(reg.cert(&key(1)), Some(&again), "{what}");
            assert!(reg.check(&key(1), Caps::REMOTE, 400).is_ok(), "{what}");
            assert!(reg.check_presented(&key(1), &again.encode(), Caps::REMOTE, 400).is_ok());
            // The cert from before the revocation still doesn't get in on
            // its own: the held, newer one is what counts.
            assert_eq!(reg.devices(400)[0].status, Status::Current, "{what}");
            assert_eq!(reg.effective_revocations().count(), 0, "{what}");
            assert_eq!(reg.revocations().count(), 1, "{what}");
            let back = Registry::import(&reg.export()).unwrap();
            assert!(!back.is_revoked(&key(1)), "{what}");
        }

        // A view that only saw the revocation refuses even the newer cert
        // when the device merely shows it: it comes back once the record
        // of the new cert arrives.
        let mut old = Registry::new(a.user());
        old.add_revocation(rev.clone()).unwrap();
        for c in [&cert, &again] {
            assert_eq!(
                old.check_presented(&key(1), &c.encode(), Caps::REMOTE, 400),
                Err(Refusal::Revoked)
            );
        }
        old.add_cert(again.clone()).unwrap();
        assert!(old.check_presented(&key(1), &cert.encode(), Caps::REMOTE, 400).is_ok());

        // Forgotten again: a newer revocation wins over the newer cert.
        let mut reg = Registry::new(a.user());
        reg.add_revocation(rev).unwrap();
        assert_eq!(reg.add_cert(again).unwrap(), Change::Added(key(1)));
        assert_eq!(
            reg.add_revocation(a.revoke(&key(1), 302)).unwrap(),
            Change::Revoked(key(1))
        );
        assert!(reg.is_revoked(&key(1)));
        assert_eq!(reg.add_revocation(a.revoke(&key(1), 250)).unwrap(), Change::None);
        assert_eq!(reg.revoked_at(&key(1)), Some(302));
    }

    #[test]
    fn newer_cert_wins_and_presented_key_must_match() {
        let (a, mut reg, cert) = setup();
        reg.add_cert(cert.clone()).unwrap();
        let narrower = a
            .certify(
                &CertRequest {
                    device: key(1),
                    kind: DeviceKind::Remote,
                    caps: Caps::NONE,
                    name: "ARC".into(),
                },
                150,
                None,
            )
            .unwrap();
        assert_eq!(reg.add_cert(narrower).unwrap(), Change::Updated(key(1)));
        assert_eq!(reg.add_cert(cert.clone()).unwrap(), Change::None);
        // The device still presents its old cert: the newer held one rules.
        assert_eq!(
            reg.check_presented(&key(1), &cert.encode(), Caps::REMOTE, 200),
            Err(Refusal::MissingCap)
        );
        assert_eq!(
            reg.check_presented(&key(3), &cert.encode(), Caps::NONE, 200),
            Err(Refusal::KeyMismatch)
        );
    }

    #[test]
    fn records_and_presence() {
        let (a, mut reg, cert) = setup();
        assert_eq!(
            reg.apply_record(&cert_key(&key(1)), &cert.encode(), &key(7), 200)
                .unwrap(),
            Change::Added(key(1))
        );
        assert!(
            reg.apply_record(&cert_key(&key(2)), &cert.encode(), &key(7), 200)
                .is_err(),
            "key/value mismatch"
        );
        let p = Presence {
            seen_ms: 5,
            ticket: "enet1x".into(),
        };
        // Only the device itself announces itself.
        assert!(reg.apply_record(&seen_key(&key(1)), &p.encode(), &key(7), 200).is_err());
        assert_eq!(
            reg.apply_record(&seen_key(&key(1)), &p.encode(), &key(1), 200).unwrap(),
            Change::Presence(key(1))
        );
        assert_eq!(reg.presence(&key(1)), Some(&p));
        reg.add_revocation(a.revoke(&key(1), 300)).unwrap();
        assert_eq!(reg.presence(&key(1)), None);
        assert!(reg
            .apply_record(
                &seen_key(&key(1)),
                &Presence {
                    seen_ms: 9,
                    ticket: String::new()
                }
                .encode(),
                &key(1),
                400
            )
            .is_err());
        let keys: Vec<String> = reg.records().into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, vec![revoked_key(&key(1))]);
    }
}
