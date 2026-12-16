//! macOS: resize a window while keeping its TOP edge where it is (EXP-716).
//!
//! gpui's `Window::resize` is `-[NSWindow setContentSize:]`, and AppKit's
//! coordinate space grows from the bottom-left — so a content-sized palette
//! that grows as results land would climb UP the screen instead of extending
//! down like a dropdown (Windows' `SetWindowPos(SWP_NOMOVE)` and X11's
//! configure both keep the top-left, so macOS is the odd one out). This
//! re-derives the frame from the content rect with the top pinned and hands
//! it to `-setFrame:display:`, which takes the same `windowDidResize` path a
//! hand-drag does, so gpui's viewport follows on its own.
//!
//! Runs OFF any window/app borrow: `setFrame:` notifies the delegate
//! synchronously, and gpui's resize callback re-enters the App to update the
//! window's bounds — the reason gpui's own `resize` spawns onto the
//! foreground executor first. We do the same; the NSWindow is retained across
//! the hop and `isVisible` gates a window closed in between (gpui opens its
//! windows `releasedWhenClosed: NO`, so the pointer stays valid either way).

#![cfg(target_os = "macos")]

use cocoa::base::{id, nil, BOOL, NO};
use cocoa::foundation::{NSPoint, NSRect, NSSize};
use gpui::{App, Pixels, Size, Window};
use objc::{msg_send, sel, sel_impl};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Resize `window`'s CONTENT box to `size`, keeping its top-left corner fixed.
/// Returns `false` when the native window cannot be reached — callers fall
/// back to `Window::resize`.
pub(crate) fn resize_keeping_top(window: &Window, cx: &App, size: Size<Pixels>) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return false;
    };
    let ns_view = appkit.ns_view.as_ptr() as id;
    let ns_window: id = unsafe { msg_send![ns_view, window] };
    if ns_window == nil {
        return false;
    }
    let _: id = unsafe { msg_send![ns_window, retain] };
    let width = f64::from(size.width);
    let height = f64::from(size.height);
    cx.foreground_executor()
        .spawn(async move {
            unsafe {
                // Apply even while the window is hidden (Cmd-H mid-query):
                // the caller latches the requested height and would otherwise
                // never re-request it once the window comes back (EXP-716).
                // The retain above keeps a closed window alive for this hop.
                let frame: NSRect = msg_send![ns_window, frame];
                let content: NSRect = msg_send![ns_window, contentRectForFrameRect: frame];
                let top = content.origin.y + content.size.height;
                let next = NSRect::new(
                    NSPoint::new(content.origin.x, top - height),
                    NSSize::new(width, height),
                );
                let next_frame: NSRect = msg_send![ns_window, frameRectForContentRect: next];
                let visible: BOOL = msg_send![ns_window, isVisible];
                let _: () = msg_send![ns_window, setFrame: next_frame display: visible != NO];
                let _: () = msg_send![ns_window, release];
            }
        })
        .detach();
    true
}

/// EXP-1923: `window` takes no click: each goes to the window under it, and
/// a click can never make it key (`-[NSWindow setIgnoresMouseEvents:]`;
/// gpui's `set_input_region` is a no-op on macOS). Whether the window
/// reports it back; `false` when the native window cannot be reached.
pub(crate) fn ignore_mouse(window: &Window) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return false;
    };
    let ns_view = appkit.ns_view.as_ptr() as id;
    let ns_window: id = unsafe { msg_send![ns_view, window] };
    if ns_window == nil {
        return false;
    }
    // A plain property set: no delegate callback re-enters gpui.
    let _: () = unsafe { msg_send![ns_window, setIgnoresMouseEvents: cocoa::base::YES] };
    let ignores: BOOL = unsafe { msg_send![ns_window, ignoresMouseEvents] };
    ignores != NO
}

/// #EXP-2805: `window`'s window-server number (the input guard lets a
/// press through only this one of ours, the banner).
pub(crate) fn window_number(window: &Window) -> Option<i64> {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return None;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let ns_view = appkit.ns_view.as_ptr() as id;
    let ns_window: id = unsafe { msg_send![ns_view, window] };
    if ns_window == nil {
        return None;
    }
    let number: cocoa::foundation::NSInteger = unsafe { msg_send![ns_window, windowNumber] };
    Some(number as i64)
}
