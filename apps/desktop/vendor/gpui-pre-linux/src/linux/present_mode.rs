//! Exponential patch (DESKTOP-2): the present mode every window asks for.
//!
//! FIFO hands the next image out only after the display took the last one:
//! `get_current_texture` waits for a vblank, on the main thread, up to wgpu's
//! one-second frame timeout per wait. On X11 a window on no CRTC (another
//! workspace, minimized but still mapped by a compositing window manager)
//! gets the X server's fake vblank, once a second, and the NVIDIA driver
//! waits in a sleep loop: the IDE's main thread hung for 2.0 s at a time in
//! `hrtimer_nanosleep`, outside every span, right after a frame's paint
//! (GlitchTip DESKTOP-2, Linux Mint X11 on an RTX 4090). Mailbox replaces
//! the queued image instead of waiting behind it, so an acquire never waits
//! for the display; where a surface lacks it the renderer falls back to FIFO.
//! Not enough on its own (#EXP-2731: 0.14.206 still hung 2.0 s): the acquire
//! also waits for an image the presentation engine still holds, so
//! `acquire_backoff` caps every wait and skips the frame instead.

use gpui_wgpu::wgpu::PresentMode;

/// What the X11 and the Wayland window ask their surface for.
pub(crate) const SURFACE_PRESENT_MODE: PresentMode = PresentMode::Mailbox;

/// Pure: an acquire in `mode` may wait for the display to take a frame.
#[cfg(test)]
fn acquire_waits_for_the_display(mode: PresentMode) -> bool {
    matches!(mode, PresentMode::Fifo | PresentMode::FifoRelaxed | PresentMode::AutoVsync)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DESKTOP-2: no window asks for a mode whose acquire waits on a
    /// vblank (the X11 window asked for none, i.e. FIFO).
    #[test]
    fn windows_ask_for_a_mode_that_never_waits_for_the_display() {
        assert!(!acquire_waits_for_the_display(SURFACE_PRESENT_MODE));
        assert!(acquire_waits_for_the_display(PresentMode::Fifo));
    }
}
