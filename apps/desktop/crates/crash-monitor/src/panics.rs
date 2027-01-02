//! #AOS-5: a panic report says where, never what. A panic's own words can
//! quote what it was working on (a slice that cuts a character shows the
//! text: a mail, a chat). [`note`] runs in the panic hook before the one
//! that sends, [`wordless`] first in `before_send`: the words go, and the
//! event is titled and grouped by the file and function instead, with the
//! exact place and a kind from a closed list as tags. The log on this
//! computer keeps the words.

use std::cell::RefCell;
use std::panic::PanicHookInfo;

use sentry_types::protocol::v7::Event;

const OWN_CRATES: &[&str] = include!(concat!(env!("OUT_DIR"), "/own_crates.rs"));
/// Binaries whose crate is named other than their package.
const OWN_PREFIXES: &[&str] = &["arcos_", "exponential_", "exp_"];
/// The hooks between a panic and its report: no place of a panic.
const HOOKS: &[&str] = &["install_panic_hook", "note_panic_places", "quiet_panics"];

struct Note {
    file: String,
    ours: bool,
    line: u32,
    column: u32,
    kind: &'static str,
}

thread_local! {
    static NOTE: RefCell<Option<Note>> = const { RefCell::new(None) };
}

/// In the panic hook, before the report is made: this panic's place and
/// kind. Never panics.
pub fn note(info: &PanicHookInfo<'_>) {
    let words = info.payload().downcast_ref::<&str>().copied().or_else(|| info.payload().downcast_ref::<String>().map(String::as_str));
    let kind = words.map_or("other", kind_of);
    let noted = info.location().map(|at| {
        let (file, ours) = file_of(at.file());
        Note { file, ours, line: at.line(), column: at.column(), kind }
    });
    let _ = NOTE.try_with(|slot| slot.try_borrow_mut().map(|mut slot| *slot = noted));
}

/// First in `before_send`: takes a panic's words out of its event. One
/// sent again from disk keeps its place; one an older version kept there
/// with its words loses them.
pub fn wordless(event: &mut Event<'_>) {
    if !event.exception.values.iter().any(is_panic) || event.tags.contains_key("panic_kind") {
        return;
    }
    let noted = NOTE.try_with(|slot| slot.try_borrow_mut().ok().and_then(|mut slot| slot.take())).ok().flatten();
    let mut title = None;
    for exception in event.exception.values.iter_mut().filter(|exception| is_panic(exception)) {
        let functions: Vec<&str> = exception.stacktrace.iter().flat_map(|stack| stack.frames.iter().rev()).filter_map(|frame| frame.function.as_deref()).collect();
        title = title_of(noted.as_ref(), own_function(&functions));
        exception.value = title.clone();
    }
    event.tags.insert("panic_kind".into(), noted.as_ref().map_or("other", |at| at.kind).into());
    if let Some(at) = noted {
        event.tags.insert("panic_location".into(), format!("{}:{}:{}", at.file, at.line, at.column));
    }
    if let Some(title) = title {
        event.fingerprint = vec!["panic".into(), title.into()].into();
    }
}

fn is_panic(exception: &sentry_types::protocol::v7::Exception) -> bool {
    exception.mechanism.as_ref().is_some_and(|mechanism| mechanism.ty == "panic")
}

/// `backend-arc/src/hub.rs in Hub::route`; for a panic in a library the
/// function of ours that led there (`ede_connectors::mail::read::text`).
/// Without the line, which moves between versions.
fn title_of(noted: Option<&Note>, function: Option<Vec<String>>) -> Option<String> {
    match (noted, function) {
        (Some(at), Some(path)) if at.ours => {
            let name = &path[1..];
            Some(format!("{} in {}", at.file, name[name.len().saturating_sub(2)..].join("::")))
        }
        (_, Some(path)) => Some(path.join("::")),
        (Some(at), None) => Some(at.file.clone()),
        (None, None) => None,
    }
}

/// `file` from the crate on (it may be the build machine's absolute path),
/// and whether it is ours.
fn file_of(file: &str) -> (String, bool) {
    let file = file.replace('\\', "/");
    if let Some((_, rest)) = file.split_once("/registry/src/").and_then(|(_, rest)| rest.split_once('/')) {
        return (rest.to_owned(), false);
    }
    if let Some((_, rest)) = file.split_once("/git/checkouts/").and_then(|(_, rest)| rest.split_once('/')) {
        return (rest.to_owned(), false);
    }
    if let Some((_, rest)) = file.split_once("/library/") {
        return (rest.to_owned(), false);
    }
    match file.rsplit_once("crates/") {
        Some((_, rest)) => (rest.to_owned(), true),
        None => (file.rsplit_once('/').map_or(file.clone(), |(_, name)| name.to_owned()), false),
    }
}

/// The innermost function of ours of a stack (innermost first): its path,
/// the crate first.
fn own_function(functions: &[&str]) -> Option<Vec<String>> {
    // Inside of it are only the hooks.
    let panic = functions.iter().position(|function| function.contains("rust_panic_with_hook")).unwrap_or(0);
    functions[panic..].iter().filter(|function| !HOOKS.iter().any(|hook| function.contains(hook))).map(|function| path_of(function)).find(|path| {
        path.len() > 1 && (OWN_CRATES.contains(&path[0].as_str()) || OWN_PREFIXES.iter().any(|own| path[0].starts_with(own)))
    })
}

/// `<ede_shell::Hub<T> as Trait>::route::{{closure}}::h0123456789abcdef`
/// as `ede_shell`, `Hub`, `route`: no generics, hashes or closures.
fn path_of(function: &str) -> Vec<String> {
    let function = function.strip_prefix("_<").map_or_else(|| function.to_owned(), |rest| format!("<{rest}")).replace("..", "::");
    let plain = match function.strip_prefix('<').and_then(|rest| Some((rest, closing(rest)?))) {
        Some((rest, end)) => {
            let (of, as_trait) = split_as(&rest[..end]);
            // `<F as FnOnce>`: a parameter says nothing, its trait does.
            let of = if without_generics(of).contains("::") { of } else { as_trait.unwrap_or(of) };
            format!("{}{}", without_generics(of), without_generics(&rest[end + 1..]))
        }
        None => without_generics(&function),
    };
    plain
        .split("::")
        .map(|part| part.split('[').next().unwrap_or_default().trim_start_matches(['&', '*']).trim_start_matches("mut ").trim_start_matches("dyn ").trim())
        .filter(|part| !part.is_empty() && *part != "_" && !part.starts_with('{') && !is_hash(part))
        .map(str::to_owned)
        .collect()
}

/// Where the `<` just before `text` closes.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 1;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if before != '-' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at);
        }
        before = c;
    }
    None
}

/// `A as B` outside any `<…>`.
fn split_as(text: &str) -> (&str, Option<&str>) {
    let mut depth = 0i32;
    for (at, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ' ' if depth == 0 && text[at..].starts_with(" as ") => return (&text[..at], Some(&text[at + 4..])),
            _ => {}
        }
    }
    (text, None)
}

fn without_generics(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        match closing(&rest[at + 1..]) {
            Some(end) => rest = &rest[at + 1 + end + 1..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn is_hash(part: &str) -> bool {
    part.len() == 17 && part.starts_with('h') && part[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The kind of panic its words say, one of these and never a word of them.
/// (`expect` only where the standard library adds its own words.)
fn kind_of(words: &str) -> &'static str {
    const STARTS: &[(&str, &str)] = &[
        ("index out of bounds", "index_out_of_bounds"),
        ("called `Option::unwrap()`", "unwrap_none"),
        ("called `Result::unwrap()`", "unwrap_err"),
        ("called `Result::unwrap_err()`", "unwrap_err"),
        ("attempt to divide by zero", "divide_by_zero"),
        ("attempt to calculate the remainder with a divisor of zero", "divide_by_zero"),
        ("internal error: entered unreachable code", "unreachable"),
        ("not implemented", "unimplemented"),
        ("not yet implemented", "unimplemented"),
        ("assertion ", "assertion"),
        ("already borrowed", "borrow"),
        ("already mutably borrowed", "borrow"),
        ("RefCell already", "borrow"),
        ("byte index ", "text_slice"),
        ("start byte index ", "text_slice"),
        ("end byte index ", "text_slice"),
        ("range start index ", "slice_range"),
        ("range end index ", "slice_range"),
        ("slice index starts at ", "slice_range"),
    ];
    if words.starts_with("attempt to ") && words.ends_with(" with overflow") {
        return "overflow";
    }
    STARTS.iter().find(|(start, _)| words.starts_with(start)).map_or("other", |(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentry_types::protocol::v7::{Exception, Frame, Mechanism, Stacktrace};

    fn path(function: &str) -> String {
        path_of(function).join("::")
    }

    #[test]
    fn a_function_is_named_without_generics_hashes_and_closures() {
        for (function, plain) in [
            ("ede_shell::hub::Hub::route::h0123456789abcdef", "ede_shell::hub::Hub::route"),
            ("ede_shell::hub::Hub<T>::route::{{closure}}::{{closure}}", "ede_shell::hub::Hub::route"),
            ("<ede_shell::hub::Hub<alloc::string::String> as core::ops::Drop>::drop", "ede_shell::hub::Hub::drop"),
            ("_<ede_shell..hub..Hub as core..ops..Drop>::drop", "ede_shell::hub::Hub::drop"),
            ("<F as alloc::boxed::FnBox<A>>::call_box", "alloc::boxed::FnBox::call_box"),
            ("ede_shell[0123456789abcdef]::route::<fn(u8) -> u8>::{closure#0}", "ede_shell::route"),
            ("main", "main"),
            ("<broken", "broken"),
            ("", ""),
        ] {
            assert_eq!(path(function), plain.replace("broken", ""), "{function}");
        }
    }

    #[test]
    fn a_kind_is_one_of_ours_and_never_a_word() {
        for (words, kind) in [
            ("index out of bounds: the len is 3 but the index is 5", "index_out_of_bounds"),
            ("called `Option::unwrap()` on a `None` value", "unwrap_none"),
            ("called `Result::unwrap()` on an `Err` value: Dear Lea", "unwrap_err"),
            ("attempt to add with overflow", "overflow"),
            ("byte index 5 is not a char boundary; it is inside 'é' of `Dear Léa`", "text_slice"),
            ("Dear Lea", "other"),
        ] {
            assert_eq!(kind_of(words), kind);
        }
    }

    fn event(functions: &[&str]) -> Event<'static> {
        // Sentry's order: the innermost last.
        let frames = functions.iter().rev().map(|function| Frame { function: Some((*function).into()), ..Default::default() }).collect();
        let exception = Exception {
            ty: "panic".into(),
            value: Some("byte index 5 is out of bounds of `Dear Lea`".into()),
            mechanism: Some(Mechanism { ty: "panic".into(), ..Default::default() }),
            stacktrace: Some(Stacktrace { frames, ..Default::default() }),
            ..Default::default()
        };
        Event { exception: vec![exception].into(), ..Default::default() }
    }

    fn noted(file: &str, line: u32) {
        let (file, ours) = file_of(file);
        NOTE.with(|slot| *slot.borrow_mut() = Some(Note { file, ours, line, column: 9, kind: "text_slice" }));
    }

    const STACK: &[&str] = &["observability::install_panic_hook::{{closure}}", "std::panicking::rust_panic_with_hook", "core::panicking::panic_fmt", "core::str::slice_error_fail", "regex::find", "backend_arc::hub::Hub::route::{{closure}}", "backend_arc::run"];

    #[test]
    fn a_panic_is_titled_and_grouped_by_its_file_and_function() {
        noted("/build/apps/desktop/crates/backend-arc/src/hub.rs", 412);
        let mut first = event(STACK);
        wordless(&mut first);
        assert_eq!(first.exception.values[0].value.as_deref(), Some("backend-arc/src/hub.rs in Hub::route"));
        assert_eq!(first.tags["panic_location"], "backend-arc/src/hub.rs:412:9");
        assert_eq!(first.tags["panic_kind"], "text_slice");
        // Another version's line: the same group.
        noted("crates\\backend-arc\\src\\hub.rs", 430);
        let mut moved = event(STACK);
        wordless(&mut moved);
        assert_eq!(moved.fingerprint, first.fingerprint);
        // In another function: another.
        noted("crates/backend-arc/src/hub.rs", 430);
        let mut other = event(&["backend_arc::hub::Hub::close"]);
        wordless(&mut other);
        assert_ne!(other.fingerprint, first.fingerprint);
    }

    #[test]
    fn a_panic_in_a_library_is_named_after_our_code() {
        noted("/rustc/0123/library/core/src/str/mod.rs", 833);
        let mut event = event(STACK);
        wordless(&mut event);
        assert_eq!(event.exception.values[0].value.as_deref(), Some("backend_arc::hub::Hub::route"));
        assert_eq!(event.tags["panic_location"], "core/src/str/mod.rs:833:9");
    }

    #[test]
    fn a_stack_without_names_leaves_the_file() {
        noted("crates/backend-arc/src/hub.rs", 412);
        let mut event = event(&[]);
        wordless(&mut event);
        assert_eq!(event.exception.values[0].value.as_deref(), Some("backend-arc/src/hub.rs"));
    }

    #[test]
    fn a_report_from_disk_keeps_its_place_and_an_old_one_loses_its_words() {
        noted("crates/backend-arc/src/hub.rs", 412);
        let mut kept = event(STACK);
        wordless(&mut kept);
        let sent = kept.clone();
        wordless(&mut kept);
        assert_eq!(kept, sent);
        let mut old = event(&[]);
        wordless(&mut old);
        assert_eq!(old.exception.values[0].value, None);
    }
}
