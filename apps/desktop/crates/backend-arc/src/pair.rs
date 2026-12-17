//! Pairing this runner with the user's phone (`docs/registry.md`
//! "Pairing"): the runner shows its `enet1…` ticket (a QR code) and its
//! pairing code; the phone scans it, offers its user, and this side answers
//! with a signed request (kind runner, caps `runner`). The person compares
//! the codes on both screens; the phone's `Approver` grants the certificate
//! and the user's device list.

use std::sync::Arc;
use std::time::Duration;

use device_registry::{Candidate, CandidateStep, Caps, DeviceKind};
use enet_core::{Event, Node};

use crate::store::Paired;

/// Why pairing ended without a certificate.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    #[error("the phone declined")]
    Declined,
    #[error("no phone paired within {0:?}")]
    Timeout(Duration),
    #[error("{0}")]
    Failed(String),
}

/// How long the phone that answered stays let in afterwards: its answer
/// reaches us before eNet's acknowledgement reaches it, and closing at once
/// would show the phone an error for a pairing that went through.
const ANSWERED_GRACE: Duration = Duration::from_secs(1);

/// What the person sees while it waits.
#[derive(Clone, Debug)]
pub struct Waiting {
    /// The `enet1…` ticket the phone scans.
    pub ticket: String,
    /// The code both screens show, `XXXXX XXXXX`.
    pub code: String,
}

/// Runs the candidate's side on `node` (whose identity is `seed`) until a
/// phone grants a certificate. Opens the node's access for the window and
/// closes it again.
pub async fn pair(
    node: Arc<Node>,
    seed: [u8; 32],
    name: &str,
    timeout: Duration,
    on_waiting: impl FnOnce(&Waiting),
) -> Result<Paired, PairError> {
    let mut events = node
        .events()
        .ok_or_else(|| PairError::Failed("the node's events are taken".into()))?;
    let mut candidate = Candidate::new(&seed, DeviceKind::Runner, Caps::RUNNER, name);
    // Open before anyone sees the ticket: a phone that dials at once is let in.
    node.access().set_open(true);
    on_waiting(&Waiting {
        ticket: node.ticket().to_string(),
        code: candidate.code(),
    });
    let mut answered = None;
    let result = tokio::time::timeout(timeout, async {
        while let Some(e) = events.recv().await {
            let Event::Chat { from, message } = e else { continue };
            let step = match candidate.on_message(&message.body) {
                Ok(step) => step,
                Err(err) => {
                    log::warn!("arc pairing: from {from}: {err}");
                    continue;
                }
            };
            match step {
                CandidateStep::Reply(bytes) => {
                    node.send_chat(from, bytes)
                        .await
                        .map_err(|e| PairError::Failed(e.to_string()))?;
                }
                CandidateStep::Paired { cert, registry } => {
                    answered = Some(from);
                    return Ok(Paired { seed, cert, registry });
                }
                CandidateStep::Declined => {
                    answered = Some(from);
                    return Err(PairError::Declined);
                }
            }
        }
        Err(PairError::Failed("the node stopped".into()))
    })
    .await
    .unwrap_or(Err(PairError::Timeout(timeout)));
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
