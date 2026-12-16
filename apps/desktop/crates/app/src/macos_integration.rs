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
// #EXP-2827 (option 1b): the permission epoch (coding::tcc_epoch)
// ---------------------------------------------------------------------------

/// At the GUI start: hand this bundle to the permission canary, reset when
/// the stored grant still accepts older builds, and say whether the notice
/// is owed (shown only where something will ask: the app held either
/// permission before the reset, or Computer use is on). Never for a test
/// instance (`EXP_DATA_DIR`) or an unbundled build.
pub fn permission_epoch_start(computer_use_asked: bool) -> bool {
    let Some(id) = main_bundle_identifier() else { return false };
    if std::env::var_os("EXP_DATA_DIR").is_some() {
        return false;
    }
    let Some(path) = main_bundle_path() else { return false };
    let has_epoch = has_info_key("ExpTccEpoch");
    coding::tcc_epoch::init(coding::tcc_epoch::Bundle { id, path, has_epoch });
    let held = coding::tcc_epoch::holds_either();
    if coding::tcc_epoch::check() && (held || computer_use_asked) {
        coding::tcc_epoch::set_notice_due();
    }
    coding::tcc_epoch::notice_due()
}

/// Whether the main bundle's Info.plist carries `key`.
fn has_info_key(key: &str) -> bool {
    unsafe {
        let bundle = CFBundleGetMainBundle();
        if bundle.is_null() {
            return false;
        }
        let key = CFString::new(key);
        !CFBundleGetValueForInfoDictionaryKey(bundle, key.as_concrete_TypeRef()).is_null()
    }
}

/// The `.app` this process runs from (`<app>/Contents/MacOS/<exe>`).
fn main_bundle_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension().is_some_and(|ext| ext == "app")).then(|| app.to_path_buf())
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

