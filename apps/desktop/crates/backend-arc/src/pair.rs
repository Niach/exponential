//! Pairing this runner with the user's phone (`docs/registry.md`
//! "Pairing"): the runner shows a link as a QR code; the phone offers its user, and this side answers with a
//! signed request (kind runner, caps `runner`). The phone's `Approver` grants
//! the certificate and the user's device list. A phone that scanned the link
//! ([`Waiting::link`], `device_registry::scan`) proves it saw the screen; for
//! one that came with the pasted ticket, the person compares a code on both
//! screens and confirms on both.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use device_registry::scan::{SCAN_TTL_SECS, SECRET_LEN};
use device_registry::{Answer, Candidate, CandidateStep, Caps, DeviceKey, DeviceKind, PairMessage, ScanLink, ScanWindow};
use enet_core::{EndpointId, Event, Node, Ticket};
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::store::Paired;

/// One: every address makes the code finer. The phone reaches the rest
/// through the relay, which is in the ticket too.
const ADDRESSES: usize = 1;

/// The ticket with the addresses a phone can use: this computer's own in its
/// network, then public ones. One with Docker has an address per bridge,
/// which no phone reaches and which made the code unreadable. The relay finds
/// any other way.
fn short(mut ticket: Ticket, own: Option<IpAddr>) -> Ticket {
    let public = |ip: IpAddr| match ip {
        IpAddr::V4(ip) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || is_shared(ip)),
        IpAddr::V6(ip) => ip.segments()[0] & 0xe000 == 0x2000,
    };
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for addr in ticket.addrs.drain(..) {
        if Some(addr.ip()) == own { &mut first } else { &mut rest }.push(addr);
    }
    let usable: Vec<SocketAddr> = first.iter().chain(rest.iter().filter(|addr| public(addr.ip()))).copied().take(ADDRESSES).collect();
    // Without a network of its own (a test, a computer offline): whatever there is.
    ticket.addrs = if usable.is_empty() { rest.into_iter().take(ADDRESSES).collect() } else { usable };
    ticket
}

/// 100.64.0.0/10: a provider's or a VPN's.
fn is_shared(ip: Ipv4Addr) -> bool {
    ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64
}

/// The address this computer reaches the internet from. Nothing is sent.
fn own_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified())
}

/// Why pairing ended without a certificate.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    #[error("the phone declined")]
    Declined,
    #[error("no phone paired within {0:?}")]
    Timeout(Duration),
    #[error("stopped")]
    Stopped,
    #[error("{0}")]
    Failed(String),
}

/// How long the phone that answered stays let in afterwards: its answer
/// reaches us before eNet's acknowledgement reaches it, and closing at once
/// would show the phone an error for a pairing that went through.
const ANSWERED_GRACE: Duration = Duration::from_secs(1);

/// How long a phone that scanned may take to grant; then the computer shows
/// a new code.
const GRANT_WAIT: Duration = Duration::from_secs(30);
/// How long an answer to a phone may take.
const REPLY_WAIT: Duration = Duration::from_secs(10);
/// No pairing message comes near this.
const MAX_MESSAGE: usize = 256 * 1024;

/// The code on the screen. A new one replaces it every [`SCAN_TTL_SECS`]
/// (the ticket stays).
#[derive(Clone)]
pub struct Waiting {
    /// The web link for the QR code; it carries a one-time secret, so it
    /// is shown, never logged or copied.
    pub link: String,
    /// The `enet1…` ticket a person may paste instead; then both people
    /// compare a code ([`Progress::Compare`]).
    pub ticket: String,
}

/// What happens while a computer pairs, for its screen. Each one replaces
/// the one before.
pub enum Progress {
    /// Show this code (the first one, or the next).
    Waiting(Waiting),
    /// A phone scanned it; its grant follows.
    Scanned { phone: String },
    /// A phone came without a scan: ask whether it shows the same `code`,
    /// and send the person's answer. Dropping `same` is a no.
    Compare { code: String, same: oneshot::Sender<bool> },
}

/// A finished pairing.
pub struct Pairing {
    pub paired: Paired,
    /// Who should answer, when the phone that scanned said so.
    pub answer: Answer,
    /// The phone that proved it scanned the code on this screen; `None` =
    /// two people compared codes instead.
    pub scanned: Option<DeviceKey>,
}

/// What ends the wait for the next message.
enum Wake {
    Event(Option<Event>),
    /// The code is too old, or the phone that scanned it never granted.
    Renew,
    Compared(bool),
}

/// Runs the candidate's side on `node` (whose identity is `seed`) until a
/// phone grants a certificate. Opens the node's access for the window and
/// closes it again.
pub async fn pair(
    node: Arc<Node>,
    seed: [u8; 32],
    name: &str,
    timeout: Duration,
    on_progress: impl FnMut(Progress),
) -> Result<Pairing, PairError> {
    pair_until(node, seed, name, timeout, std::future::pending(), on_progress).await
}

/// [`pair`], ended early by `stop` ([`PairError::Stopped`]). A phone that is
/// being compared then hears a no: dropping the future tells it nothing.
pub async fn pair_until(
    node: Arc<Node>,
    seed: [u8; 32],
    name: &str,
    timeout: Duration,
    stop: impl std::future::Future<Output = ()>,
    mut on_progress: impl FnMut(Progress),
) -> Result<Pairing, PairError> {
    let mut events = node
        .events()
        .ok_or_else(|| PairError::Failed("the node's events are taken".into()))?;
    let mut candidate = Candidate::new(&seed, DeviceKind::Runner, Caps::RUNNER, name);
    let clock = Instant::now();
    let now = || clock.elapsed().as_secs();
    let fresh = || -> Result<[u8; SECRET_LEN], PairError> {
        let mut secret = [0u8; SECRET_LEN];
        getrandom::fill(&mut secret).map_err(|e| PairError::Failed(e.to_string()))?;
        Ok(secret)
    };
    let waiting = |secret| {
        let ticket = short(node.ticket(), own_address());
        Progress::Waiting(Waiting { ticket: ticket.to_string(), link: ScanLink { ticket, secret }.encode() })
    };
    let secret = fresh()?;
    let mut window = ScanWindow::new(secret, now());
    // Open before anyone sees the ticket: a phone that dials at once is let in.
    node.access().set_open(true);
    on_progress(waiting(secret));
    let mut renew_at = Instant::now() + Duration::from_secs(SCAN_TTL_SECS);
    let mut compared: Option<oneshot::Receiver<bool>> = None;
    let mut answered = None;
    // The phone last told no, and when.
    let mut told_no: Option<(EndpointId, Instant)> = None;
    let talk = tokio::time::timeout(timeout, async {
        loop {
            let wake = tokio::select! {
                event = events.recv() => Wake::Event(event),
                _ = tokio::time::sleep_until(renew_at), if compared.is_none() => Wake::Renew,
                same = async { compared.as_mut().expect("checked").await }, if compared.is_some() => {
                    Wake::Compared(same.unwrap_or(false))
                }
            };
            let mut show_next = false;
            let (from, step) = match wake {
                Wake::Event(None) => return Err(PairError::Failed("the node stopped".into())),
                Wake::Event(Some(Event::Chat { from, message })) => {
                    if message.body.len() > MAX_MESSAGE {
                        continue;
                    }
                    let had_scan = candidate.scanned().is_some();
                    match candidate.on_message(from.as_bytes(), &message.body, &mut window, now()) {
                        Ok(step) => {
                            if let Some(scan) = candidate.scanned().filter(|_| !had_scan) {
                                compared = None;
                                renew_at = Instant::now() + GRANT_WAIT;
                                on_progress(Progress::Scanned { phone: scan.name.clone() });
                            }
                            (Some(from), step)
                        }
                        Err(err) => {
                            log::warn!("arc pairing: from {from}: {err}");
                            continue;
                        }
                    }
                }
                Wake::Event(Some(_)) => continue,
                Wake::Renew => {
                    candidate.abandon();
                    (None, CandidateStep::Withdrawn)
                }
                Wake::Compared(same) => {
                    compared = None;
                    let peer = candidate.peer().and_then(|peer| EndpointId::from_bytes(&peer).ok());
                    if same {
                        // The grant may still be on its way.
                        renew_at = Instant::now() + Duration::from_secs(SCAN_TTL_SECS);
                        match candidate.confirm() {
                            Some(step) => (peer, step),
                            None => continue,
                        }
                    } else {
                        // Heard no more, so its grant is refused. Told as well: a
                        // phone that said yes already takes its certificate back.
                        candidate.reject();
                        reply(&node, peer, PairMessage::Decline.encode());
                        told_no = peer.map(|peer| (peer, Instant::now()));
                        (None, CandidateStep::Withdrawn)
                    }
                }
            };
            match step {
                CandidateStep::Reply(bytes) => reply(&node, from, bytes),
                CandidateStep::Compare { reply: bytes, code } => {
                    reply(&node, from, bytes);
                    let (same, answer) = oneshot::channel();
                    compared = Some(answer);
                    on_progress(Progress::Compare { code, same });
                }
                CandidateStep::Held => {}
                CandidateStep::Withdrawn => {
                    compared = None;
                    show_next = true;
                }
                CandidateStep::Paired { cert, registry } => {
                    answered = from;
                    let scan = candidate.scanned();
                    return Ok(Pairing {
                        paired: Paired { seed, cert, registry },
                        answer: scan.map_or(Answer::Unset, |scan| scan.answer),
                        scanned: scan.map(|scan| scan.approver),
                    });
                }
                CandidateStep::Declined => {
                    answered = from;
                    return Err(PairError::Declined);
                }
            }
            if show_next {
                let secret = fresh()?;
                window.renew(secret, now());
                renew_at = Instant::now() + Duration::from_secs(SCAN_TTL_SECS);
                on_progress(waiting(secret));
            }
        }
    });
    let result = tokio::select! {
        talked = talk => talked.unwrap_or(Err(PairError::Timeout(timeout))),
        () = stop => Err(PairError::Stopped),
    };
    if compared.is_some() {
        // Nobody here answered: as good as a no. The phone may have said yes.
        answered = candidate.peer().and_then(|peer| EndpointId::from_bytes(&peer).ok());
        reply(&node, answered, PairMessage::Decline.encode());
    } else if answered.is_none() {
        // Its no is still on the way.
        answered = told_no.filter(|(_, at)| at.elapsed() < ANSWERED_GRACE).map(|(phone, _)| phone);
    }
    let access = node.access();
    let answered = answered.filter(|p| !access.allowed_peers().contains(p));
    if let Some(phone) = answered {
        access.allow(phone);
    }
    access.set_open(false);
    if let Some(phone) = answered {
        tokio::time::sleep(ANSWERED_GRACE).await;
        access.revoke(&phone);
    }
    result
}

/// Answers a peer beside the pairing: one that can't be reached is its own
/// problem.
fn reply(node: &Arc<Node>, to: Option<EndpointId>, bytes: Vec<u8>) {
    let (Some(to), node) = (to, node.clone()) else { return };
    tokio::spawn(async move {
        match tokio::time::timeout(REPLY_WAIT, node.send_chat(to, bytes)).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => log::warn!("arc pairing: answer {to}: {err}"),
            Err(_) => log::warn!("arc pairing: answer {to}: no answer in time"),
        }
    });
}

/// The ticket as a terminal QR code (two rows per line).
pub fn qr(text: &str) -> String {
    match qrcode::QrCode::new(text.as_bytes()) {
        Ok(code) => code
            .render::<qrcode::render::unicode::Dense1x2>()
            .dark_color(qrcode::render::unicode::Dense1x2::Light)
            .light_color(qrcode::render::unicode::Dense1x2::Dark)
            .quiet_zone(true)
            .build(),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(addrs: &[&str], own: &str) -> Vec<String> {
        let id = enet_core::Identity::from_bytes([7; 32]).endpoint_id();
        let ticket = Ticket { addrs: addrs.iter().map(|addr| addr.parse().unwrap()).collect(), ..Ticket::new(id) };
        short(ticket, own.parse().ok()).addrs.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_code_carries_the_addresses_a_phone_reaches() {
        let docker = ["172.17.0.1:5", "172.18.0.1:5", "10.89.0.1:5", "100.90.1.2:5", "[fd00::1]:5", "[fe80::1]:5"];
        let all = [&docker[..], &["192.168.1.7:5", "93.184.216.34:5", "[2a02::1]:5", "[2a02::2]:5"]].concat();
        assert_eq!(left(&all, "192.168.1.7"), ["192.168.1.7:5"]);
        assert_eq!(left(&all, ""), ["93.184.216.34:5"]);
        assert_eq!(left(&["127.0.0.1:5"], "192.168.1.7"), ["127.0.0.1:5"]);
        assert_eq!(left(&docker, "").len(), ADDRESSES);
    }
}
