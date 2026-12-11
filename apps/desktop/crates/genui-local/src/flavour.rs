//! The local models' Express flavour → the core Express the app compiles.
//!
//! The models write a2ui-express's `at_exponential_express` extension
//! (what [`crate::grammar`] allows): a `theme(base=…, bg=#fafafa, …)` line,
//! `style(k1, "…")` classes, `s="flex col g24 …"` / `s=k1` on components,
//! `#hex` colours inside the theme. The core catalog does not declare that
//! extension, so `eui_core::express::compile` rejects all of it.
//!
//! [`normalize`] compiles the answer with a compiler over the EXTENDED core
//! catalog ([`crate::grammar::extended_catalog`]): the extension expands at
//! compile time into plain A2UI 1.0 (classes and `s=` into `style` maps, the
//! theme into the surface's `metadata.extensions.at_exponential_theme`).
//! Those messages are decompiled with the CORE compiler
//! (`eui_core::express::decompile`), which knows no sugar, so the result is
//! canonical core Express, and the theme rides along as the surface's
//! `extensions=` argument.

use std::sync::OnceLock;

use eui_core::express::a2ui_express::compile::Compiler;
use eui_core::express::a2ui_express::schema::Catalog;
use eui_core::express::RawPart;

/// The surface id a block without its own `surface(…)` line targets.
const SURFACE: &str = "main";

/// The compiler over the extended core catalog, built once.
pub fn extended_compiler() -> &'static Compiler {
    static COMPILER: OnceLock<Compiler> = OnceLock::new();
    COMPILER.get_or_init(|| {
        let json = crate::grammar::extended_catalog().to_string();
        let catalog = Catalog::from_json_str(&json).expect("the extended Express catalog loads");
        Compiler::new(vec![catalog], None).expect("the extended Express catalog is usable")
    })
}

/// A model's answer (one `<a2ui>` block, the flavour above) → one `<a2ui>`
/// block of core Express. An answer the extended compiler does not take
/// comes back as its block, trimmed and unchanged (the core compiler then
/// reports why); an answer without a block comes back trimmed.
pub fn normalize(answer: &str) -> String {
    let Some(block) = first_block(answer) else {
        return answer.trim().to_string();
    };
    let Ok(messages) = extended_compiler().compile(&block, SURFACE) else {
        return wrap(&block);
    };
    match eui_core::express::decompile(&messages) {
        Ok(core) => wrap(&core),
        Err(e) => {
            log::warn!("genui-local: the flavour compiled but does not decompile: {e}");
            wrap(&block)
        }
    }
}

/// The first block's Express (its tags dropped, trimmed); `None` = no
/// block (prose only).
pub fn first_block(answer: &str) -> Option<String> {
    eui_core::express::unwrap(answer).into_iter().find_map(|part| match part {
        RawPart::Block { a2ui_raw, .. } => Some(a2ui_raw.trim().to_string()),
        RawPart::Text { .. } => None,
    })
}

fn wrap(express: &str) -> String {
    format!("<a2ui>\n{}\n</a2ui>", express.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn core(source: &str) -> Vec<Value> {
        eui_core::express::compile(source, SURFACE).unwrap_or_else(|e| panic!("core compile: {e}\n{source}"))
    }

    fn component<'a>(messages: &'a [Value], id: &str) -> &'a Value {
        messages
            .iter()
            .filter_map(|m| {
                m.pointer("/updateComponents/components")
                    .or_else(|| m.pointer("/createSurface/components"))
                    .and_then(Value::as_array)
            })
            .flatten()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("no component {id}: {messages:?}"))
    }

    #[test]
    fn the_core_compiler_rejects_the_flavour() {
        let source = "<a2ui>\nsurface(\"main\")\nroot = Box(s=\"p16\", children=[])\n</a2ui>";
        assert!(eui_core::express::compile(source, SURFACE).is_err());
        assert!(extended_compiler().compile(source, SURFACE).is_ok());
    }

    #[test]
    fn classes_and_shorthand_become_style_maps() {
        let answer = "<a2ui>\nsurface(\"main\")\nstyle(k1, \"p16\")\nroot = Box(s=k1, children=[t])\nt = Text(text=\"Hi\", s=\"p8\")\n</a2ui>";
        let out = normalize(answer);
        assert!(!out.contains("s="), "{out}");
        assert!(!out.contains("style(k1"), "{out}");
        let messages = core(&out);
        let flavoured = extended_compiler().compile(answer, SURFACE).unwrap();
        assert_eq!(component(&messages, "root")["style"], component(&flavoured, "root")["style"]);
        assert!(component(&messages, "root")["style"].is_object());
        assert_eq!(component(&messages, "t")["text"], "Hi");
    }

    #[test]
    fn the_theme_survives_as_the_surface_extension() {
        let answer = "<a2ui>\nsurface(\"main\")\ntheme(base=\"light\", primary=#2563eb)\nroot = Text(text=\"Hi\")\n</a2ui>";
        let out = normalize(answer);
        assert!(!out.contains("theme("), "{out}");
        // Its colours stay as strings in the surface's extension.
        assert!(out.contains("extensions="), "{out}");
        let messages = core(&out);
        let flavoured = extended_compiler().compile(answer, SURFACE).unwrap();
        let theme = |m: &[Value]| m.iter().find_map(|m| m.pointer("/createSurface/metadata/extensions/at_exponential_theme").cloned());
        assert!(theme(&flavoured).is_some());
        assert_eq!(theme(&messages), theme(&flavoured));
    }

    /// #EXP-2717: the trained frame (rounds 7 and 8): no surface line, the
    /// theme first, classes after it.
    #[test]
    fn the_trained_frame_normalises() {
        let answer = "<a2ui>\ntheme(base=\"light\", primary=#2563eb)\n$/form/email = \"\"\nstyle(k1, \"p16\")\nroot = Box(s=k1, children=[t])\nt = Text(text=\"Hi\")\n</a2ui>";
        let out = normalize(answer);
        assert!(!out.contains("theme(") && !out.contains("(s=") && !out.contains("style(k1"), "{out}");
        let messages = core(&out);
        assert_eq!(component(&messages, "t")["text"], "Hi");
        assert!(messages.iter().any(|m| m.pointer("/createSurface/metadata/extensions/at_exponential_theme").is_some()), "{messages:?}");
    }

    #[test]
    fn core_express_stays_core_express() {
        let answer = "  <a2ui>\nsurface(\"main\")\nroot = Text(text=\"Hi\")\n</a2ui>\n";
        let out = normalize(answer);
        assert_eq!(core(&out), core(answer));
    }

    #[test]
    fn what_neither_compiler_takes_comes_back_trimmed() {
        let answer = "\n<a2ui>\nroot = Nope(\n</a2ui>  ";
        assert_eq!(normalize(answer), "<a2ui>\nroot = Nope(\n</a2ui>");
        assert_eq!(normalize("  plain words "), "plain words");
    }
}
