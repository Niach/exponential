//! #ARC-46: how much memory the graphics card has free. A game or another big
//! program may use the card at the same time; the speech models only stay out
//! of it while there is too little room for them.

use etalk_crispasr::gpu_memory::{card, gb};

/// The most the models process had on the card (an RTX 4090, CUDA, CrispASR
/// 0.8.55, 2026-12-30), its 0.4 GB for CUDA itself included. The voice: 4020
/// MiB while it loads and in its longest sentences, 3280 MiB between them.
pub(crate) const VOICE: u64 = 4_220_000_000;
/// The recognizer: 1670 MiB over 36 s of sound (1298 over 9 s, 2166 over 73 s).
/// Both together: 4520 MiB over the same 36 s.
pub(crate) const RECOGNIZER: u64 = 1_760_000_000;
/// What another program may take after this one looked.
pub(crate) const RESERVE: u64 = 500_000_000;

/// Whether the card has room for `most` bytes: `Err` = what to tell the
/// person.
pub(crate) fn room_for(most: u64) -> Result<(), String> {
    check(most, card().map(|card| card.free))
}

/// The same with the `free` bytes known.
pub(crate) fn check(most: u64, free: Option<u64>) -> Result<(), String> {
    etalk_crispasr::gpu_memory::check(most + RESERVE, free)
}

/// The free memory, for the log.
pub(crate) fn free() -> String {
    card().map_or_else(|| "unknown".into(), |card| gb(card.free))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_too_little_memory_keeps_the_models_away() {
        const GB: u64 = 1_000_000_000;
        assert_eq!(check(2 * GB, Some(3 * GB)), Ok(()), "whoever has the rest");
        assert_eq!(check(2 * GB, Some(GB)), Err("only 1.0 GB of graphics memory is free, it needs 2.5 GB".into()));
        assert_eq!(check(2 * GB, None), Ok(()), "a card that can't be asked");
    }
}
