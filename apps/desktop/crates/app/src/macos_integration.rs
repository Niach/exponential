//! macOS: assert THIS bundle as the default `exponential://` handler at
//! startup — the macOS analog of the Linux [`crate::desktop_integration`]
//! (§5.7).
//!
//! Unlike Linux, macOS needs no in-app file writing to REGISTER the handler:
//! Launch Services auto-registers a launched `.app` from its Info.plist
//! `CFBundleURLTypes` (`assets/packaging/Info.plist` declares `exponential`).
//! What macOS has no automatic equivalent for is Linux's "re-assert myself as
//! the *default* each launch" (the `mimeapps.list` default write). This does
//! that one thing: `LSSetDefaultHandlerForURLScheme(exponential, <our bundle
//! id>)`, so whichever channel (prod vs staging) was launched most recently
//! wins the callback — mirroring the Linux behaviour and surviving a stray
//! reappearance of another `exponential:` claimant.
//!
//! No-op unless we are actually running from a bundle whose id we can read: a
//! bare `cargo run` binary has no Info.plist identifier, and registering an
//! id that isn't on disk would break the callback. Best-effort throughout —
//! a failure just means the user may need to pick the handler once; it must
//! never block startup.
//!
//! #EXP-2148: only the user's app asserts itself
//! ([`updater::install::macos_handler_skip`]): a test instance
//! (`EXP_DATA_DIR`) or a bundle whose Info.plist declares no `exponential`
//! scheme registers nothing, as on Linux (#EXP-1875).

#![cfg(target_os = "macos")]

use std::ffi::c_void;

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};

/// The deep-link scheme (EXP-41 single source) — must match the
/// `CFBundleURLSchemes` entry in the packaged Info.plist.
const SCHEME: &str = api::login::OAUTH_CALLBACK_SCHEME;

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    /// Deprecated-but-functional LaunchServices call (still used by Zed et al.).
    /// Silent for private app schemes like `exponential://` (only the protected
    /// http/https/mailto handlers prompt). Returns an `OSStatus` (0 == ok).
    fn LSSetDefaultHandlerForURLScheme(scheme: CFStringRef, bundle_id: CFStringRef) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFBundleGetMainBundle() -> *mut c_void;
    fn CFBundleGetIdentifier(bundle: *mut c_void) -> CFStringRef;
    fn CFBundleGetValueForInfoDictionaryKey(bundle: *mut c_void, key: CFStringRef) -> CFTypeRef;
    static kCFPreferencesCurrentApplication: CFStringRef;
    fn CFPreferencesSetAppValue(key: CFStringRef, value: *const c_void, app: CFStringRef);
}

/// EXP-1589: text draws like web's. The web app and every eUI surface set
/// `-webkit-font-smoothing: antialiased` (no stem darkening); gpui's macOS
/// text system dilates every glyph unless this app's `AppleFontSmoothing`
/// preference is 0, which made desktop labels and titles read heavier than
/// web at the same weight. Set in THIS app's preference domain only (the
/// user's global setting stays untouched), BEFORE gpui reads it: its text
/// system caches the value once.
pub fn match_web_font_smoothing() {
    let key = CFString::new("AppleFontSmoothing");
    let zero = core_foundation::number::CFNumber::from(0i32);
    unsafe {
        CFPreferencesSetAppValue(
            key.as_concrete_TypeRef(),
            zero.as_concrete_TypeRef() as *const c_void,
            kCFPreferencesCurrentApplication,
        );
    }
}

/// Assert this running bundle as the default `exponential://` handler. Safe
/// to call unconditionally: it returns early when unbundled (dev `cargo run`).
pub fn ensure_scheme_registered() {
    let Some(bundle_id) = main_bundle_identifier() else {
        // Unbundled (dev `cargo run`): there is nothing to register. Build and
        // launch the `.app` (`bun run macapp:desktop`, then open it) for
        // exponential:// routing.
        return;
    };
    let data_dir = std::env::var_os("EXP_DATA_DIR");
    if let Some(why) = updater::install::macos_handler_skip(data_dir.as_deref(), &declared_url_schemes(), SCHEME) {
        eprintln!("[exp-desktop] not registering {SCHEME}://: {}", why.reason());
        return;
    }

    let scheme = CFString::new(SCHEME);
    let id = CFString::new(&bundle_id);
    let status = unsafe {
        LSSetDefaultHandlerForURLScheme(scheme.as_concrete_TypeRef(), id.as_concrete_TypeRef())
    };
    if status != 0 {
        eprintln!(
            "[exp-desktop] {SCHEME}:// default-handler assertion returned OSStatus {status}"
        );
    }
}

// ---------------------------------------------------------------------------
// #EXP-2827 (option 1b): the permission epoch
// ---------------------------------------------------------------------------

/// The Info.plist key the release's designated requirement names
/// (`info [ExpTccEpoch] = "<n>"`): macOS keeps Screen Recording and
/// Accessibility for a requirement, so an older signed Exponential (which
/// has no such key) cannot use a grant made for this epoch.
const EPOCH_KEY: &str = "ExpTccEpoch";

/// Whether this start must drop the two grants (pure): the bundle carries
/// an epoch and the marker does not name it. Whether a stored grant already
/// carries the new requirement cannot be read without Full Disk Access, so
/// this is once per epoch.
fn epoch_needs_reset(epoch: Option<&str>, marker: Option<&str>) -> bool {
    match epoch.map(str::trim).filter(|epoch| !epoch.is_empty()) {
        Some(epoch) => marker.map(str::trim) != Some(epoch),
        None => false,
    }
}

/// Where the epoch this app last reset for is kept, per bundle id (prod and
/// staging apart). A program that deletes it makes the next start reset and
/// ask the person again: a nuisance, never a way in.
fn epoch_marker(bundle_id: &str) -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|dir| dir.join("Exponential").join(format!("tcc-epoch-{bundle_id}")))
}

/// At the first start of a build with a new permission epoch: reset this
/// app's own Screen Recording and Accessibility (`tccutil`, the app's own id
/// only), once, before anything asks for them; the ordinary permission flow
/// then asks again and macOS stores the new requirement. Only the user's
/// app: never a test instance (`EXP_DATA_DIR`), the CLI daemon or a helper
/// mode (they never reach here).
/// `true` = reset now (the app explains it before anything asks).
pub fn reset_permissions_for_new_epoch() -> bool {
    let Some(bundle_id) = main_bundle_identifier() else { return false };
    if std::env::var_os("EXP_DATA_DIR").is_some() {
        return false;
    }
    let epoch = info_string(EPOCH_KEY);
    let Some(marker) = epoch_marker(&bundle_id) else { return false };
    let stored = std::fs::read_to_string(&marker).ok();
    if !epoch_needs_reset(epoch.as_deref(), stored.as_deref()) {
        return false;
    }
    let epoch = epoch.unwrap_or_default();
    for service in ["ScreenCapture", "Accessibility"] {
        let status = std::process::Command::new("/usr/bin/tccutil")
            .args(["reset", service, &bundle_id])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if !status.as_ref().is_ok_and(|status| status.success()) {
            log::warn!("[tcc] could not reset {service} for epoch {epoch}: {status:?}");
        }
    }
    log::info!("[tcc] permissions reset for epoch {epoch}");
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(err) = std::fs::write(&marker, &epoch) {
        log::warn!("[tcc] the epoch marker could not be written: {err}");
    }
    true
}

/// A string value of the main bundle's Info.plist.
fn info_string(key: &str) -> Option<String> {
    unsafe {
        let bundle = CFBundleGetMainBundle();
        if bundle.is_null() {
            return None;
        }
        let key = CFString::new(key);
        let value = CFBundleGetValueForInfoDictionaryKey(bundle, key.as_concrete_TypeRef());
        if value.is_null() {
            return None;
        }
        // Get Rule: not owned.
        CFType::wrap_under_get_rule(value).downcast::<CFString>().map(|value| value.to_string())
    }
}

/// The running process's bundle identifier, or `None` when not launched from a
/// `.app` (a bare executable has a main bundle but no `CFBundleIdentifier`).
fn main_bundle_identifier() -> Option<String> {
    unsafe {
        let bundle = CFBundleGetMainBundle();
        if bundle.is_null() {
            return None;
        }
        let id_ref = CFBundleGetIdentifier(bundle);
        if id_ref.is_null() {
            return None;
        }
        // `CFBundleGetIdentifier` follows the Get Rule (we do not own the ref),
        // so wrap under the get rule (retain-on-wrap / release-on-drop).
        Some(CFString::wrap_under_get_rule(id_ref).to_string())
    }
}

/// Every `CFBundleURLSchemes` entry of the main bundle's Info.plist
/// `CFBundleURLTypes` (empty when it declares none or isn't a bundle).
fn declared_url_schemes() -> Vec<String> {
    // Get Rule throughout: nothing here is owned, so wrap under the get rule.
    let get = |dict: CFTypeRef, key: &str| -> Option<CFType> {
        if dict.is_null() {
            return None;
        }
        let dict = unsafe { CFType::wrap_under_get_rule(dict) }.downcast::<CFDictionary>()?;
        let key = CFString::new(key);
        let value = dict.find(key.as_concrete_TypeRef() as *const c_void)?;
        (!value.is_null()).then(|| unsafe { CFType::wrap_under_get_rule(*value) })
    };
    let items = |array: CFType| -> Vec<CFType> {
        array.downcast::<CFArray>().map_or_else(Vec::new, |array| {
            array.iter().filter(|item| !item.is_null()).map(|item| unsafe { CFType::wrap_under_get_rule(*item) }).collect()
        })
    };
    let url_types = unsafe {
        let bundle = CFBundleGetMainBundle();
        if bundle.is_null() {
            return Vec::new();
        }
        let key = CFString::new("CFBundleURLTypes");
        let value = CFBundleGetValueForInfoDictionaryKey(bundle, key.as_concrete_TypeRef());
        if value.is_null() {
            return Vec::new();
        }
        CFType::wrap_under_get_rule(value)
    };
    items(url_types)
        .into_iter()
        .filter_map(|url_type| get(url_type.as_CFTypeRef(), "CFBundleURLSchemes"))
        .flat_map(items)
        .filter_map(|scheme| scheme.downcast::<CFString>().map(|scheme| scheme.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_epoch_resets_once() {
        assert!(epoch_needs_reset(Some("2"), None), "first start of epoch 2");
        assert!(epoch_needs_reset(Some("2"), Some("1")));
        assert!(!epoch_needs_reset(Some("2"), Some("2\n")), "already reset for it");
        assert!(!epoch_needs_reset(None, None), "a build without an epoch never resets");
        assert!(!epoch_needs_reset(Some(" "), None));
    }
}
