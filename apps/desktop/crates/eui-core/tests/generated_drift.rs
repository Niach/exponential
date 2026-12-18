//! The crate's copies of the generated constants must equal the package's
//! (`packages/exponential-ui/generated/*.rs`): the generator writes both,
//! `generate.test.ts` gates the package side, this gates the crate side.

const PKG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/generated");
const CRATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/generated");

fn same(a: &str, b: &str) {
    let x = std::fs::read_to_string(a).unwrap_or_else(|e| panic!("{a}: {e}"));
    let y = std::fs::read_to_string(b).unwrap_or_else(|e| panic!("{b}: {e}"));
    assert!(x == y, "{b} differs from {a}: run `bun run --filter @exponential_app/eui generate`");
}

#[test]
fn the_generated_copies_match_the_package() {
    same(&format!("{PKG}/catalog.generated.rs"), &format!("{CRATE}/catalog.rs"));
    same(&format!("{PKG}/catalog.themes.generated.rs"), &format!("{CRATE}/themes.rs"));
    same(&format!("{PKG}/catalog.descriptions.generated.rs"), &format!("{CRATE}/descriptions.rs"));
    same(&format!("{PKG}/xid.rs"), &format!("{CRATE}/xid.rs"));
}

/// VAPP-106: the embedded catalog is the RUNTIME one: no description or
/// example anywhere (the text is behind the `descriptions` feature).
#[test]
fn the_embedded_catalog_carries_no_text() {
    use eui_core::catalog::CORE;
    for (name, def) in &CORE.components {
        assert!(def.description.is_empty(), "{name}: description embedded");
        assert!(def.example.is_none(), "{name}: example embedded");
        for (prop, schema) in &def.props {
            assert!(schema.description.is_empty(), "{name}.{prop}: description embedded");
        }
    }
    for (name, def) in &CORE.defs {
        assert!(def.description.is_empty(), "{name}: description embedded");
    }
}

#[cfg(feature = "descriptions")]
#[test]
fn the_descriptions_cover_every_component() {
    use eui_core::catalog::{descriptions, CORE};
    let d = descriptions();
    for name in CORE.components.keys() {
        let entry = &d["components"][name];
        assert!(entry["description"].as_str().is_some_and(|s| !s.is_empty()), "{name}");
    }
}

/// VAPP-106: without `builtin-themes` only the default theme is embedded.
#[cfg(not(feature = "builtin-themes"))]
#[test]
fn without_builtin_themes_only_the_default_is_embedded() {
    assert_eq!(eui_core::themes::BUILTIN_THEME_IDS, [eui_core::themes::DEFAULT_THEME_ID]);
    assert!(eui_core::themes::builtin_theme("playful").is_none());
    let (theme, issues) = eui_core::themes::theme_or_default(&serde_json::json!("playful"));
    assert_eq!(theme.id, eui_core::themes::DEFAULT_THEME_ID);
    assert!(!issues.is_empty());
}

#[test]
fn the_embedded_catalog_parses_and_the_built_ins_load() {
    use eui_core::catalog::{CORE, CORE_MACROS, TOKEN_GROUPS};
    assert_eq!(CORE.components.len(), 122, "#EDE-358: + Diff, Graph; #EXP-2204: + LogView, LogLines, JobGraph; round 4: + NavBar, Footer, Hero, MediaCard, DayStrip, AvatarGroup, Board, MapPlaceholder; + AvatarBadge; #FEED-237: + MessageStatus; #FEED-232: + CountBadge; #EXP-1760: + IconPicker, ColorPicker; #EDE-65: + Embed; #EXP-1629: + KeyRecorder, KbdGroup; + Window; round 8: + Canvas; #VAPP-285: + Tree; VAPP-280: + SettingsRow; VAPP-217: + RecordForm, RecordTable; VAPP-232: + Calendar, Timeline; EXP-1280: + ChoiceTiles; N-12: + DockCard; VAPP-126: + the six layout macros; NEW-77: + VoiceWave; VAPP-162: + the round-5 five; EXP-1495: + Outline, Mosaic; EXP-1586: + ZoomableImage; EXP-1604: + Motion");
    assert_eq!(CORE_MACROS.len(), 62, "#EXP-2204: + LogView; round 4: + NavBar, Footer, Hero, MediaCard, DayStrip, AvatarGroup, Board, MapPlaceholder; + AvatarBadge; #FEED-237: + MessageStatus; #EXP-1760: + IconPicker, ColorPicker; #EXP-1629: + KeyRecorder, KbdGroup; + Window; #VAPP-285: + Tree; VAPP-280: + SettingsRow; VAPP-217: + RecordForm, RecordTable; VAPP-232: + Calendar, Timeline; VAPP-162: + MessageBubble, CallSurface, Plan; EXP-1495: + Outline, Mosaic");
    assert_eq!(TOKEN_GROUPS.keys().map(String::as_str).collect::<Vec<_>>(), eui_core::generated::catalog::TOKEN_GROUPS);
    for id in eui_core::themes::BUILTIN_THEME_IDS {
        assert!(eui_core::themes::builtin_theme(id).is_some(), "{id}");
    }
}
