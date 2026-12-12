//! EXP-261 byte-parity gate for the vendored WYSIWYG editor
//! ([`gpui_markdown_editor`]): every [`super::serialize::CONTRACT_FIXTURES`]
//! string must survive the vendored engine's own parse→serialize unchanged —
//! its serializer IS the canonical form on the save path (the WYSIWYG editor
//! deliberately does NOT run comrak [`super::canonicalize`] over its output,
//! which would destroy constructs like tables that the vendored engine
//! legitimately round-trips). This suite is what makes that boundary safe.

use std::sync::Arc;

use gpui::{AppContext as _, SharedString, TestAppContext};
use gpui_markdown_editor::{
    MarkdownEditor, MarkdownEditorEnvironment, MarkdownEditorMode, MarkdownEditorOptions,
    ReferenceDecorator, ReferenceKind, ReferenceSpan,
};

use super::serialize::CONTRACT_FIXTURES;
use super::{issue_ref_ranges, mention_ranges, normalize_for_wysiwyg};

#[gpui::test]
async fn contract_fixtures_survive_wysiwyg_round_trip(cx: &mut TestAppContext) {
    for (name, md) in CONTRACT_FIXTURES {
        let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, (*md).to_string(), None));
        let first = editor.update(cx, |editor, cx| editor.markdown(cx));
        assert_eq!(&first, md, "wysiwyg round-trip diverged for fixture {name}");

        // Idempotency: re-importing the serialized form must be a fixpoint.
        let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, first.clone(), None));
        let second = editor.update(cx, |editor, cx| editor.markdown(cx));
        assert_eq!(
            second, first,
            "wysiwyg round-trip not idempotent for fixture {name}"
        );
    }
}

// Known, deliberate divergence (documented in the vendored crate's NOTICE):
// an intra-word `*` (e.g. `c*d`) IS emphasis-capable in GFM, so the vendored
// serializer escapes it (`c\*d`) — semantically identical on every client,
// one-time byte churn on first WYSIWYG save of such text.
#[gpui::test]
async fn intra_word_asterisk_escapes_once_then_stays_stable(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, "a_b and c*d".to_string(), None));
    let first = editor.update(cx, |editor, cx| editor.markdown(cx));
    assert_eq!(first, "a_b and c\\*d");
    let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, first.clone(), None));
    let second = editor.update(cx, |editor, cx| editor.markdown(cx));
    assert_eq!(second, first);
}

/// EXP-697: the `\`-at-end-of-line hard break web, iOS and Android write is
/// not in the vendored engine's escape table, so it used to reach the reader
/// as a LITERAL backslash and get written straight back out. The host pre-pass
/// (`normalize_for_wysiwyg`) hands the engine the two-space spelling it does
/// round-trip, so the break survives and the backslash never shows up.
#[gpui::test]
async fn backslash_hard_breaks_reach_the_engine_as_two_space_breaks(cx: &mut TestAppContext) {
    let round_trip = |markdown: &str, cx: &mut TestAppContext| {
        let editor = cx.new(|cx| {
            MarkdownEditor::from_markdown(cx, normalize_for_wysiwyg(markdown), None)
        });
        editor.update(cx, |editor, cx| editor.markdown(cx))
    };

    for (stored, expected) in [
        ("alpha\\\nbeta", "alpha  \nbeta"),
        ("> alpha\\\n> beta", "> alpha  \n> beta"),
        ("- alpha\\\n  beta", "- alpha  \n  beta"),
    ] {
        let saved = round_trip(stored, cx);
        assert_eq!(saved, expected, "hard break lost for {stored:?}");
        // …and the form it now stores is a fixpoint.
        assert_eq!(round_trip(&saved, cx), saved, "not a fixpoint: {saved:?}");
    }

    // An ESCAPED backslash at end of line is a literal character plus a soft
    // break, not a hard break — it must survive as the character.
    assert_eq!(round_trip("back\\\\\nmore", cx), "back\\\\\nmore");
    // Code is never touched.
    assert_eq!(
        round_trip("```\nalpha\\\nbeta\n```", cx),
        "```\nalpha\\\nbeta\n```"
    );
}

/// EXP-925: two Shift+Enters in a row on the web write a hard break with
/// NOTHING on its line, and that line used to survive the pre-pass untouched —
/// so the IDE drew a bare `\` where every other client draws an empty line,
/// and the vendored serializer then wrote it back ESCAPED (`\\`), turning the
/// break into a permanent literal backslash on the first desktop save.
///
/// The pre-pass now gives such a line the invisible marker (the engine ends a
/// block at the first line whose `trim()` is empty, so bare spaces could not
/// carry it) and `restore_blank_line_markers` writes it back as the `\` the
/// contract stores.
#[gpui::test]
async fn an_empty_hard_break_survives_as_an_empty_line(cx: &mut TestAppContext) {
    let save = |markdown: &str, cx: &mut TestAppContext| {
        let editor = cx.new(|cx| {
            MarkdownEditor::from_markdown(cx, normalize_for_wysiwyg(markdown), None)
        });
        let saved = editor.update(cx, |editor, cx| editor.markdown(cx));
        super::restore_blank_line_markers(&saved)
    };

    // The live EXP-924 shape. It stays ONE paragraph with an empty line in it,
    // and what comes back out is a hard break, never a visible backslash.
    for stored in [
        "line one\\\n\\\nline two",
        "a\\\n\\\n\\\nb",
        "- alpha\\\n  \\\n  beta",
    ] {
        // The engine never sees a backslash-newline…
        let normalized = normalize_for_wysiwyg(stored);
        assert!(
            !normalized.contains("\\\n") && !normalized.ends_with('\\'),
            "a literal backslash reached the engine for {stored:?}: {normalized:?}"
        );
        // …and the marker never leaves it.
        let saved = save(stored, cx);
        assert!(
            !saved.contains('\u{200b}'),
            "the marker leaked into the save for {stored:?}: {saved:?}"
        );
        assert!(
            !saved.contains("\\\\"),
            "the break was escaped into a literal backslash for {stored:?}: {saved:?}"
        );
        // The empty line is still there, as the `\` line the contract stores.
        assert!(
            saved.lines().any(|line| line.trim() == "\\"),
            "the empty line was dropped for {stored:?}: {saved:?}"
        );
        // …and the form it now stores is a fixpoint.
        assert_eq!(save(&saved, cx), saved, "not a fixpoint: {saved:?}");
    }
}

/// EXP-322: chip TITLES are display-only. They are injected into the string
/// the editor shapes, never into the document — so a decorator that decorates
/// EVERY token with a long title must leave the serialized bytes untouched.
/// This is the gate that proves the GFM contract survived the offset-map
/// surgery; if any display text ever leaks into serialization, it goes red.
struct DecorateEverything;

impl ReferenceDecorator for DecorateEverything {
    fn scan(&self, text: &str) -> Vec<ReferenceSpan> {
        let mut spans: Vec<ReferenceSpan> = mention_ranges(text)
            .into_iter()
            .map(|range| ReferenceSpan {
                range,
                kind: ReferenceKind::Mention,
                display_suffix: None,
                icon: None,
            })
            .chain(issue_ref_ranges(text).into_iter().map(|range| ReferenceSpan {
                range,
                kind: ReferenceKind::IssueRef,
                display_suffix: Some(SharedString::from(
                    "a deliberately long display-only chip title",
                )),
                // EXP-423: the icon triggers the leading NBSP gutter
                // injection — this gate proves the gutter (like the title)
                // never leaks into serialization.
                icon: Some(gpui_markdown_editor::ChipIcon {
                    svg_path: SharedString::from("icons/circle.svg"),
                    color: gpui::Hsla::default(),
                }),
            }))
            .collect();
        spans.sort_by_key(|span| span.range.start);
        spans
    }
}

/// The injection lives in `BlockTextElement::request_layout`, so a decorated
/// editor that is never laid out never injects anything — asserting on such an
/// editor's serialization proves nothing. Every chip assertion below therefore
/// PAINTS the editor in a real window first, and only then serializes.
fn painted_chip_editor<'a>(
    markdown: &str,
    mode: MarkdownEditorMode,
    cx: &'a mut TestAppContext,
) -> (
    gpui::Entity<MarkdownEditor>,
    &'a mut gpui::VisualTestContext,
) {
    let markdown = markdown.to_string();
    let (editor, cx) = cx.add_window_view(|_window, cx| {
        MarkdownEditor::new(
            markdown,
            MarkdownEditorOptions {
                mode,
                environment: MarkdownEditorEnvironment {
                    reference_decorator: Some(Arc::new(DecorateEverything)),
                    ..MarkdownEditorEnvironment::default()
                },
                ..MarkdownEditorOptions::default()
            },
            cx,
        )
    });
    // Two frames: the first applies the pending focus handshake, the second
    // lays out (and therefore injects into) the focused block as well.
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    (editor, cx)
}

#[gpui::test]
async fn contract_fixtures_survive_a_chip_decorating_round_trip(cx: &mut TestAppContext) {
    for (name, md) in CONTRACT_FIXTURES {
        let (editor, cx) = painted_chip_editor(md, MarkdownEditorMode::Rendered, cx);
        let round_tripped = editor.update(cx, |editor, cx| editor.markdown(cx));
        assert_eq!(
            &round_tripped, md,
            "chip titles leaked into serialization for fixture {name}"
        );
    }
}

/// The tokens the chips actually decorate, exercised end to end.
#[gpui::test]
async fn issue_ref_and_mention_tokens_stay_plain_gfm_text(cx: &mut TestAppContext) {
    let src = "Ping @ada@example.com about #EXP-42 and #EXP-7";
    let (editor, cx) = painted_chip_editor(src, MarkdownEditorMode::Rendered, cx);
    assert_eq!(editor.update(cx, |editor, cx| editor.markdown(cx)), src);
}

/// EXP-322 D1/D2: the display-only title must never reach a surface whose job
/// is showing literal bytes — a fenced code block, an inline code span, or the
/// raw-source view. This paints the real thing and reads the source back.
#[gpui::test]
async fn code_and_raw_source_keep_their_literal_issue_refs(cx: &mut TestAppContext) {
    let src = "```ts\n// see #EXP-42 for context\n```\n\nprose `#EXP-42` and #EXP-42";
    {
        let (editor, cx) = painted_chip_editor(src, MarkdownEditorMode::Rendered, cx);
        assert_eq!(editor.update(cx, |editor, cx| editor.markdown(cx)), src);
    }
    // The raw-source view is the same document with every byte shown literally
    // — a chip title there would be the editor lying about the file.
    let (editor, cx) = painted_chip_editor(src, MarkdownEditorMode::Source, cx);
    assert_eq!(editor.update(cx, |editor, cx| editor.markdown(cx)), src);
}

/// EXP-726: a literal backslash immediately before a pipe inside a table cell.
/// `\|` is GFM's pipe escape and `\\` its backslash escape, so the wire form of
/// the cell text `a\|b` is `a` + THREE backslashes + `|` + `b`. Both desktop
/// pipelines have to agree on that byte for byte — the block serializer
/// (`serialize::escape_cell_pipes`) and the vendored WYSIWYG engine — or a save
/// through one editor silently turns the pipe back into a cell separator for
/// the other. Platform-local (NOT a contract fixture: no cross-client suite
/// carries it yet).
#[gpui::test]
async fn backslash_before_a_table_pipe_round_trips_byte_identically(cx: &mut TestAppContext) {
    let md = "| a\\\\\\|b | c |\n| --- | --- |\n| 1 | 2 |";

    // (a) the comrak block pipeline.
    assert_eq!(
        super::serialize::blocks_to_markdown(&super::parse::markdown_to_blocks(md)),
        md
    );

    // (b) the vendored WYSIWYG engine, plus its own fixpoint.
    let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, md.to_string(), None));
    let first = editor.update(cx, |editor, cx| editor.markdown(cx));
    assert_eq!(first, md);
    let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, first.clone(), None));
    assert_eq!(editor.update(cx, |editor, cx| editor.markdown(cx)), first);
}

/// EXP-726 (review): a PIPE inside a CODE SPAN. `\|` is GFM's pipe escape even
/// in there — the cell splitter resolves it before the inline parser ever sees
/// the backticks — but the vendored engine's inline serializer emits a code
/// span's source RAW, so the backslash run reaching the cell layer can be ODD,
/// unlike the escaped literal text everywhere else. The cell layer therefore
/// pads that run (`table::escape_cell_pipes`); the bare `.replace('|', "\\|")`
/// it used to do shipped `` `grep 'a\|b'` `` as `a` + TWO backslashes + `|`,
/// which the splitter reads as a backslash PAIR plus a CELL SEPARATOR — a
/// surplus cell whose tail the next parse drops. Platform-local (NOT a contract
/// fixture: no cross-client suite carries it yet).
#[gpui::test]
async fn code_span_pipes_in_table_cells_round_trip_byte_identically(cx: &mut TestAppContext) {
    for md in [
        // A bare pipe in a code span: escaped, nothing else touched.
        "| `a\\|b` | c |\n| --- | --- |\n| 1 | 2 |",
        // A backslash the pipe does not touch stays bare.
        "| `a\\b\\|c` | d |\n| --- | --- |\n| 1 | 2 |",
    ] {
        // (a) the comrak block pipeline.
        assert_eq!(
            super::serialize::blocks_to_markdown(&super::parse::markdown_to_blocks(md)),
            md,
            "block pipeline diverged for {md:?}"
        );

        // (b) the vendored WYSIWYG engine, plus its own fixpoint.
        let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, md.to_string(), None));
        let first = editor.update(cx, |editor, cx| editor.markdown(cx));
        assert_eq!(first, md);
        let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, first.clone(), None));
        assert_eq!(editor.update(cx, |editor, cx| editor.markdown(cx)), first);
    }

    // A LITERAL backslash immediately before the pipe INSIDE the code span. The
    // code span holds TWO backslashes here (a code span keeps every byte, so
    // `\\` is not an escape in there), so the run reaching the cell layer is
    // even and the wire form is `a` + THREE backslashes + `|`: the vendored
    // engine's fixpoint.
    //
    // KNOWN, out of scope, asserted for the WYSIWYG side ONLY: a backslash
    // adjacent to a pipe inside a code span is not REPRESENTABLE (the splitter
    // can only emit backslashes in pairs), so every client gains one per save.
    // The comrak block pipeline run-doubles this one unconditionally (3 -> 5 ->
    // 9); the fix here keeps the vendored engine from making it worse and, at
    // an ODD run, from losing the cell tail outright.
    let md = "| `a\\\\\\|b` | c |\n| --- | --- |\n| 1 | 2 |";
    let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, md.to_string(), None));
    let first = editor.update(cx, |editor, cx| editor.markdown(cx));
    assert_eq!(first, md);
    let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, first.clone(), None));
    assert_eq!(editor.update(cx, |editor, cx| editor.markdown(cx)), first);
}

/// EXP-728: nested tables are unsupported — the flat model HOISTS a table out
/// of its list item / blockquote (`serialize::TABLE_HOIST_FIXTURES`), and the
/// hoisted form is the canonical one, so it must survive the vendored engine
/// unchanged too. Deliberate, documented divergence: the vendored engine keeps
/// a quote-nested table it is handed (`document.rs`
/// `imports_quote_with_native_table_child`) and emits a list-nested one
/// unindented, which the natives then hoist on their next parse. Nothing
/// asserts the nested inputs through the WYSIWYG for that reason.
#[gpui::test]
async fn hoisted_table_fixtures_survive_wysiwyg_round_trip(cx: &mut TestAppContext) {
    for (name, _nested, hoisted) in super::serialize::TABLE_HOIST_FIXTURES {
        let editor = cx.new(|cx| MarkdownEditor::from_markdown(cx, (*hoisted).to_string(), None));
        let first = editor.update(cx, |editor, cx| editor.markdown(cx));
        assert_eq!(&first, hoisted, "wysiwyg round-trip diverged for fixture {name}");
    }
}

