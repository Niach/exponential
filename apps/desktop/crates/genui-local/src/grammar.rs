//! The Express GBNF a local genUI model decodes under (llama.cpp
//! `llama-server`'s `grammar` field).
//!
//! Vendored from our gramtool (Niach/a2ui-gen-eui,
//! `crates/a2ui-gen-eui/src/grammar.rs`, the generator of the round 4
//! `gen.gbnf` the r6 GGUFs were benched with): the GBNF spelling of a
//! SCREEN only (no Lark/llguidance, no patch grammar), on the a2ui-express
//! this build pins (=0.4.2, through `eui_core::express::a2ui_express`).
//! Rule names, order and bodies are gramtool's, so both write the same bytes
//! for the same catalog (`tests/express-eui.gbnf` is the golden).
//!
//! The catalog is the core catalog this build carries
//! (`eui_core::express::EXPRESS_CATALOG_JSON`) with a2ui-express's
//! `at_exponential_express` extension declared ([`extended_catalog`]): the
//! models write that flavour (a `theme(...)` line, `style(kN, "…")` classes,
//! `s=`, `#hex` colours inside the theme), which [`crate::flavour`] turns
//! back into core Express.
//!
//! What the grammar pins down: the frame (`<a2ui>`, `surface("main")`, an
//! optional theme, data lines, classes `k1`, `k2`, … in order, `root = …`
//! first, one statement per line, `</a2ui>`), per component the property
//! names, per property the values its schema allows, and the function names.
//! Syntax is ASCII and every repetition is bounded, so a model caught in a
//! loop meets the end of the grammar before its token limit. Being
//! context-free it cannot check ids (that a referenced id is defined, once):
//! that is the compiler's.

use std::collections::HashMap;
use std::sync::OnceLock;

use eui_core::express::a2ui_express::ext::{self, motion, style, theme};
use serde_json::Value;

const COMMON: &str = "common_types.json#/$defs/";

/// What a reply starts with (gramtool's `prompt::REPLY_START`; the
/// trained frame drops the surface line: [`trained_frame`]).
const REPLY_START: &str = "<a2ui>\nsurface(\"main\")\n";

/// How many more of a repeated item a rule takes after the first.
const MORE_ITEMS: usize = 127;
const MORE_ENTRIES: usize = 63;
const MORE_ARGS: usize = 31;
/// Data lines before `root`, statements after it.
const MAX_DATA: usize = 64;
const MAX_STMTS: usize = 300;
/// Classes a screen defines: `style(k1, …)` to `style(k64, …)`, in order.
const MAX_CLASSES: usize = 64;

/// The extension declaration the extended catalog carries (the round 4
/// catalog's, `cat4/core.express.json`).
fn extension_declaration() -> Value {
    serde_json::json!({ "version": 1, "themeFunction": "setTheme" })
}

/// The core catalog this build carries, with the `at_exponential_express`
/// extension declared (`metadata.extensions`). Built once.
pub fn extended_catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut catalog: Value = serde_json::from_str(eui_core::express::EXPRESS_CATALOG_JSON).expect("the generated Express catalog is JSON");
        let root = catalog.as_object_mut().expect("the catalog is an object");
        let metadata = root.entry("metadata").or_insert_with(|| Value::Object(Default::default()));
        let extensions = metadata
            .as_object_mut()
            .expect("metadata is an object")
            .entry("extensions")
            .or_insert_with(|| Value::Object(Default::default()));
        extensions.as_object_mut().expect("extensions is an object").insert(ext::EXTENSION.into(), extension_declaration());
        catalog
    })
}

/// The SCREEN grammar a local model drafts under, built once: gramtool's
/// GBNF over [`extended_catalog`] in the frame rounds 7 and 8 were trained
/// and benched on ([`trained_frame`]).
pub fn express_gbnf() -> &'static str {
    static GBNF: OnceLock<String> = OnceLock::new();
    GBNF.get_or_init(|| trained_frame(&gbnf(extended_catalog())))
}

/// gramtool's frame opens with `surface("main")` and an optional theme;
/// round 7's `gen7.gbnf` (what r7 and r8 were trained and benched on) has
/// no surface line and the theme first, always: `root ::= "<a2ui>\n" xtheme
/// "\n" …`. The rest of the grammar is gramtool's, byte for byte. A grammar
/// without the extension keeps its frame.
const GRAMTOOL_FRAME: &str = r#"root ::= "<a2ui>\nsurface(\"main\")\n" (xtheme "\n")? "#;
const TRAINED_FRAME: &str = r#"root ::= "<a2ui>\n" xtheme "\n" "#;

/// gramtool's screen grammar in the trained frame (see [`GRAMTOOL_FRAME`]).
pub fn trained_frame(gramtool: &str) -> String {
    match gramtool.strip_prefix(GRAMTOOL_FRAME) {
        Some(rest) => format!("{TRAINED_FRAME}{rest}"),
        None => gramtool.to_string(),
    }
}

/// #EXP-2717: the critique pass's head (round 8's `crit8.gbnf`): one to
/// eight `- ` lines in a `<critique>` block, then the screen.
const CRITIQUE_HEAD: &str = "root ::= \"<critique>\\n\" critline{1,8} \"</critique>\\n\" a2ui\n\
critline ::= \"- \" [^\\n<]{1,200} \"\\n\"\n";

/// A screen grammar behind the critique head: its start rule renamed
/// `root` → `a2ui` (the first line; no other rule is named `root`).
pub fn critique_of(screen: &str) -> String {
    let body = screen.strip_prefix("root ::= ").map(|rest| format!("a2ui ::= {rest}")).unwrap_or_else(|| screen.to_string());
    format!("{CRITIQUE_HEAD}{body}")
}

/// #EXP-2717: the grammar of the critique pass, built once: round 8's
/// `crit8.gbnf` over the catalog this build carries.
pub fn critique_gbnf() -> &'static str {
    static GBNF: OnceLock<String> = OnceLock::new();
    GBNF.get_or_init(|| critique_of(express_gbnf()))
}

/// The screen GBNF of any catalog (an A2UI catalog definition). The start
/// rule is `root`. The extension's forms only when the catalog declares it.
pub fn gbnf(catalog: &Value) -> String {
    Builder::new(catalog).build()
}

/// The rules every grammar shares (gramtool's `shared` over the one-line
/// layout: `, ` between items, `: ` after a key).
fn shared() -> String {
    let sep = r#"", ""#;
    let colon = r#"": ""#;
    let more = |item: &str, n: usize| format!("{item} ({sep} {item}){{0,{n}}}");
    let args = more("arg", MORE_ARGS);
    let anys = more("any", MORE_ITEMS);
    let anykv = more(&format!("key {colon} any"), MORE_ENTRIES);
    let datas = more("dataval", MORE_ITEMS);
    let datakv = more(&format!("key {colon} dataval"), MORE_ENTRIES);
    let checkl = more("check", MORE_ITEMS);
    let actions = more("(event | call)", MORE_ITEMS);
    let ids = more("idref", MORE_ITEMS);
    format!(
        r#"call ::= fname "(" ({args})? ")"
arg ::= (ident "=")? any
anylist ::= "[" ({anys})? "]"
anymap ::= "{{" ({anykv})? "}}"
any ::= string | number | boolean | "null" | path | event | template | call | anylist | anymap | ident | check
check ::= "?" fname ("(" ({args})? ")")?
dataval ::= string | number | boolean | "null" | path | event | template | call | datalist | datamap | check
datalist ::= "[" ({datas})? "]"
datamap ::= "{{" ({datakv})? "}}"
checks ::= check | "[" ({checkl})? "]"
event ::= "Event(" string ({sep} anymap)? ({sep} "userMessage=" (string | path | call))? ")"
action ::= event | call | "[" {actions} "]" | anymap
idref ::= ident | string | component
idlist ::= "[" ({ids})? "]"
template ::= "_template(" path {sep} ident ({sep} ident "=" any){{0,{MORE_ARGS}}} ")"
children ::= idlist | template | idref
key ::= ident | string
boolean ::= "true" | "false"
ws ::= " "
"#
    )
}

/// `[item, …]` with at most `1 + more` items.
fn list(item: &str, more: usize) -> String {
    format!(r#""[" ({item} (", " {item}){{0,{more}}})? "]""#)
}

const GBNF_TOKENS: &str = r#"ident ::= [A-Za-z_] [A-Za-z0-9_]{0,63}
string ::= "\"\"\"" tchar{0,4096} "\"\"\"" | "r\"\"\"" rtchar{0,4096} "\"\"\"" | "r\"" [^"\n]{0,4096} "\"" | "\"" char{0,4096} "\""
rtchar ::= [^"] | "\"" [^"] | "\"\"" [^"]
char ::= [^"\\\n] | "\\" [^\n]
tchar ::= [^"\\] | "\\" [^\n] | "\"" [^"\\] | "\"\"" [^"\\]
number ::= "-"? [0-9]{1,20} ("." [0-9]{1,20})? ([eE] [-+]? [0-9]{1,3})?
path ::= "$" ("/"? [A-Za-z0-9_]{1,64} ("/" [A-Za-z0-9_]{1,64}){0,7} | "/")?
abspath ::= "$/" | "$" ("/" [A-Za-z0-9_]{1,64}){1,8}
"#;

/// What a catalog declares of the `at_exponential_express` extension.
struct Ext {
    /// The `Motion(ref=…)` registry's names.
    motions: Vec<String>,
}

impl Ext {
    fn of(catalog: &Value) -> Option<Ext> {
        let decl = catalog.pointer(&format!("/metadata/extensions/{}", ext::EXTENSION))?;
        let motions = match decl {
            Value::Bool(true) => Vec::new(),
            Value::Object(o) => o.get("motions").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default(),
            _ => return None,
        };
        Some(Ext { motions })
    }
}

struct Builder<'a> {
    catalog: &'a Value,
    ext: Option<Ext>,
    rules: Vec<(String, String)>,
    /// Rule body (or `ref:<name>`) to rule name.
    memo: HashMap<String, String>,
}

/// A terminal for `text`: GBNF reads JSON string escapes.
fn lit(text: &str) -> String {
    Value::from(text).to_string()
}

impl<'a> Builder<'a> {
    fn new(catalog: &'a Value) -> Self {
        Builder { catalog, ext: Ext::of(catalog), rules: Vec::new(), memo: HashMap::new() }
    }

    fn rule(&mut self, body: String, hint: &str) -> String {
        if let Some(name) = self.memo.get(&body) {
            return name.clone();
        }
        let name = self.name(hint);
        self.memo.insert(body.clone(), name.clone());
        self.rules.push((name.clone(), body));
        name
    }

    fn name(&self, hint: &str) -> String {
        format!("{}{}", hint.to_lowercase(), self.memo.len() + 1)
    }

    fn enumeration(&mut self, values: &[Value]) -> String {
        // The literal is the value's JSON spelling, itself quoted as a terminal.
        let alts: Vec<String> = values.iter().map(|v| lit(&v.to_string())).collect();
        self.rule(alts.join(" | "), "enum")
    }

    fn union(&mut self, parts: Vec<String>) -> String {
        let mut seen: Vec<String> = Vec::new();
        for p in parts {
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
        if seen.iter().any(|p| p == "any") {
            return "any".into();
        }
        match seen.len() {
            0 => "any".into(),
            1 => seen.remove(0),
            _ => self.rule(seen.join(" | "), "u"),
        }
    }

    fn strs(&mut self, parts: &[&str]) -> String {
        self.union(parts.iter().map(|p| (*p).to_owned()).collect())
    }

    /// The rule a schema's values match.
    fn conv(&mut self, schema: &Value) -> String {
        let Some(s) = schema.as_object() else {
            return "any".into();
        };
        if let Some(r) = s.get("$ref").and_then(Value::as_str) {
            return self.reference(r);
        }
        for k in ["oneOf", "anyOf"] {
            if let Some(alts) = s.get(k).and_then(Value::as_array) {
                let parts = alts.iter().map(|x| self.conv(x)).collect();
                return self.union(parts);
            }
        }
        if let Some(parts) = s.get("allOf").and_then(Value::as_array) {
            return match parts.as_slice() {
                [only] => self.conv(only),
                _ => "any".into(),
            };
        }
        if let Some(c) = s.get("const") {
            return self.enumeration(std::slice::from_ref(c));
        }
        if let Some(values) = s.get("enum").and_then(Value::as_array) {
            return self.enumeration(values);
        }
        match s.get("type") {
            Some(Value::Array(types)) => {
                let parts = types
                    .iter()
                    .map(|t| {
                        let mut one = s.clone();
                        one.insert("type".into(), t.clone());
                        self.conv(&Value::Object(one))
                    })
                    .collect();
                self.union(parts)
            }
            Some(Value::String(t)) => match t.as_str() {
                "string" => "string".into(),
                "number" | "integer" => "number".into(),
                "boolean" => "boolean".into(),
                "null" => self.rule("\"null\"".into(), "null"),
                "array" => match s.get("items") {
                    Some(Value::Object(items)) if !items.is_empty() => {
                        let item = self.conv(&Value::Object(items.clone()));
                        if item == "idref" {
                            return "idlist".into();
                        }
                        self.rule(list(&item, MORE_ITEMS), "list")
                    }
                    _ => "anylist".into(),
                },
                "object" => self.map(s),
                _ => "any".into(),
            },
            _ if s.contains_key("properties") => self.map(s),
            _ => "any".into(),
        }
    }

    fn map(&mut self, s: &serde_json::Map<String, Value>) -> String {
        let empty = serde_json::Map::new();
        let props = s.get("properties").and_then(Value::as_object).unwrap_or(&empty);
        let extra = s.get("additionalProperties");
        if props.is_empty() && !extra.is_some_and(Value::is_object) {
            return "anymap".into();
        }
        let colon = r#"": ""#;
        let values: Vec<String> = props.values().map(|v| self.conv(v)).collect();
        // an `on` map: any event name takes an action, and a call (`on=set(…)`) stands for the map
        let events = !values.is_empty() && values.iter().all(|v| v == "action");
        let mut alts: Vec<String> = props.keys().zip(&values).map(|(k, v)| format!("{} {colon} {v}", lit(k))).collect();
        match extra {
            _ if events => alts.push(format!("key {colon} action")),
            Some(e) if e.is_object() => {
                let value = self.conv(e);
                alts.push(format!("key {colon} {value}"))
            }
            Some(Value::Bool(false)) => {}
            _ if s.get("unevaluatedProperties") == Some(&Value::Bool(false)) => {}
            _ => alts.push(format!("key {colon} any")),
        }
        let kv = self.rule(alts.join(" | "), "kv");
        let body = format!(r#""{{" ({kv} (", " {kv}){{0,{MORE_ENTRIES}}})? "}}""#);
        let map = self.rule(body, "map");
        if events {
            return self.union(vec![map, "call".into()]);
        }
        map
    }

    fn reference(&mut self, r: &str) -> String {
        if let Some(name) = r.strip_prefix(COMMON) {
            return match name {
                "DynamicString" => self.strs(&["string", "path", "call"]),
                "DynamicNumber" => self.strs(&["number", "path", "call"]),
                "DynamicBoolean" => self.strs(&["boolean", "path", "call"]),
                "DynamicStringList" => {
                    let list = self.rule(list("string", MORE_ITEMS), "strs");
                    self.strs(&[&list, "path", "call"])
                }
                "DataBinding" => "path".into(),
                "FunctionCall" => "call".into(),
                "ComponentId" | "Child" => "idref".into(),
                "ChildList" => "children".into(),
                "Action" => "action".into(),
                "CheckRule" => "check".into(),
                _ => "any".into(),
            };
        }
        let name = r.rsplit('/').next().unwrap_or(r);
        match name {
            "EuiAction" => return "action".into(),
            "ChildList" => return "children".into(),
            "check" => return "check".into(),
            _ => {}
        }
        let Some(target) = self.catalog.get("$defs").and_then(|d| d.get(name)) else {
            return "any".into();
        };
        let key = format!("ref:{name}");
        if let Some(rule) = self.memo.get(&key) {
            return rule.clone();
        }
        // Named before it is converted: types may be recursive (menuItem.items, treeItem.children).
        let hint: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        let rule = self.name(&format!("t{hint}x"));
        self.memo.insert(key, rule.clone());
        let body = self.conv(target);
        self.rules.push((rule.clone(), body));
        rule
    }

    fn component(&mut self, name: &str, schema: &Value) -> String {
        let mut props = schema.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut checkable = false;
        for part in schema.get("allOf").and_then(Value::as_array).into_iter().flatten() {
            if part.get("$ref").and_then(Value::as_str).is_some_and(|r| r.ends_with("Checkable")) {
                checkable = true;
            } else if let Some(more) = part.get("properties").and_then(Value::as_object) {
                props.extend(more.clone());
            }
        }
        let mut alts = Vec::new();
        for (p, s) in &props {
            match p.as_str() {
                "component" => {}
                // the check rules' envelope key, written inline; Express spells it `checks=`
                "@checks" => checkable = true,
                p if p.starts_with('@') => {}
                "style" => alts.push("\"style=\" anymap".to_string()),
                // `null` leaves a property unset
                _ => {
                    let value = self.conv(s);
                    let null = self.rule("\"null\"".into(), "null");
                    let value = self.union(vec![value, null]);
                    alts.push(format!("{} {value}", lit(&format!("{p}="))))
                }
            }
        }
        // a `checks` property of the component's own is an ordinary one, with the schema it declares
        if checkable && !props.contains_key("checks") {
            alts.push("\"checks=\" checks".into());
        }
        // the extension's keywords, where the component does not declare a property of that name
        if let Some(motions) = self.ext.as_ref().map(|e| e.motions.clone()) {
            let free = |k: &str| !props.contains_key(k);
            if free("s") {
                alts.push("\"s=\" xsval".into());
            }
            for (kw, _) in motion::KEYS {
                if !free(kw) {
                    continue;
                }
                let value = match *kw {
                    "enter" => self.names(motion::ENTER),
                    "exit" => self.names(motion::EXIT),
                    _ => "XUNUM".into(),
                };
                alts.push(format!("{} {value}", lit(&format!("{kw}="))));
            }
            if name == "Motion" {
                if free("ref") && !motions.is_empty() {
                    let mut sorted = motions;
                    sorted.sort();
                    let names: Vec<&str> = sorted.iter().map(String::as_str).collect();
                    let value = self.names(&names);
                    alts.push(format!("\"ref=\" {value}"));
                }
                if free("kf") {
                    alts.push("\"kf=\" XKF".into());
                }
            }
        }
        if alts.is_empty() {
            alts.push("\"visible=\" any".into());
        }
        let kw = self.rule(alts.join(" | "), "kw");
        format!(r#"{} ({kw} (", " {kw}){{0,{MORE_ARGS}}})? ")""#, lit(&format!("{name}(")))
    }

    /// An enum of string values.
    fn names(&mut self, names: &[&str]) -> String {
        let values: Vec<Value> = names.iter().map(|n| Value::from(*n)).collect();
        self.enumeration(&values)
    }

    fn build(mut self) -> String {
        let empty = serde_json::Map::new();
        let catalog = self.catalog;
        let object = |key: &str| catalog.get(key).and_then(Value::as_object).unwrap_or(&empty);
        let comps: Vec<String> = object("components")
            .iter()
            .map(|(n, s)| {
                let body = self.component(n, s);
                self.rule(body, "c")
            })
            .collect();
        let mut names: Vec<&String> = object("functions").keys().collect();
        names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
        let mut fnames: Vec<String> = names.into_iter().map(|n| lit(n)).collect();
        fnames.push("\"@index\"".into());

        let reply = lit(REPLY_START);
        // A screen's statements after `root` define other ids, so none of them is `root` again.
        let frame = match &self.ext {
            None => format!(
                "root ::= {reply} (data \"\\n\"){{0,{MAX_DATA}}} \"root = \" component \"\\n\" (stmt \"\\n\"){{0,{MAX_STMTS}}} \"</a2ui>\"\n\
                 stmt ::= data | xid \" = \" component\n"
            ),
            // The decompiler's order: a theme (part of the surface it creates, so before `root`), data,
            // then the classes `k1`, `k2`, … each once, in order (a class before its first use).
            Some(_) => format!(
                "root ::= {reply} (xtheme \"\\n\")? (data \"\\n\"){{0,{MAX_DATA}}} (xclasses \"\\n\")? \"root = \" component \"\\n\" (stmt \"\\n\"){{0,{MAX_STMTS}}} \"</a2ui>\"\n\
                 stmt ::= data | xid \" = \" component\n\
                 {}",
                classes()
            ),
        };
        let mut out = format!(
            "{frame}\
             data ::= abspath \" = \" dataval\n\
             component ::= {}\n\
             fname ::= {}\n",
            comps.join(" | "),
            fnames.join(" | ")
        );
        out.push_str(&shared());
        out.push_str(&ident_except("xid", &["root"]));
        for (name, body) in &self.rules {
            out.push_str(&format!("{name} ::= {body}\n"));
        }
        if self.ext.is_some() {
            out.push_str(&express_rules());
        }
        out + GBNF_TOKENS
    }
}

/// Rules `name ::= …` for an identifier (`ident`'s spelling) that is none of `words`: a trie over the
/// words, every other character leaving it for any identifier of the length left.
fn ident_except(name: &str, words: &[&str]) -> String {
    const MAX: usize = 64;
    let first: Vec<char> = ('A'..='Z').chain('a'..='z').chain(['_']).collect();
    let rest: Vec<char> = ('0'..='9').chain(first.iter().copied()).collect();
    let mut rules = Vec::new();
    // depth-first over the prefixes some word has
    fn node(prefix: &str, name: &str, words: &[&str], first: &[char], rest: &[char], rules: &mut Vec<String>) -> String {
        let depth = prefix.chars().count();
        let rule = if depth == 0 { name.to_owned() } else { format!("{name}{}", rules.len() + 1) };
        rules.push(String::new());
        let slot = rules.len() - 1;
        let mut next: Vec<char> = words.iter().filter_map(|w| w.strip_prefix(prefix)?.chars().next()).collect();
        next.sort();
        next.dedup();
        let class = if depth == 0 { first } else { rest };
        let others: Vec<char> = class.iter().copied().filter(|c| !next.contains(c)).collect();
        let mut alts = vec![format!("{} [A-Za-z0-9_]{{0,{}}}", char_class(&others), MAX - depth - 1)];
        for c in next {
            let child = node(&format!("{prefix}{c}"), name, words, first, rest, rules);
            alts.push(format!("{} {child}", lit(&c.to_string())));
        }
        let body = alts.join(" | ");
        rules[slot] = if depth > 0 && !words.contains(&prefix) { format!("{rule} ::= ({body})?") } else { format!("{rule} ::= {body}") };
        rule
    }
    node("", name, words, &first, &rest, &mut rules);
    rules.iter().map(|r| format!("{r}\n")).collect()
}

/// A GBNF class of exactly `chars` (ASCII).
fn char_class(chars: &[char]) -> String {
    let mut out = String::from("[");
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        while j + 1 < chars.len() && chars[j + 1] as u32 == chars[j] as u32 + 1 {
            j += 1;
        }
        out.push(chars[i]);
        if j > i {
            out.push('-');
            out.push(chars[j]);
        }
        i = j + 1;
    }
    out + "]"
}

/// A screen's classes: `style(k1, …)`, then optionally `style(k2, …)`, and so on, each once.
fn classes() -> String {
    let mut out = String::from("xclasses ::= xk1\n");
    for n in 1..=MAX_CLASSES {
        let more = if n < MAX_CLASSES { format!(" (\"\\n\" xk{})?", n + 1) } else { String::new() };
        out.push_str(&format!("xk{n} ::= {} XSWORDS \")\"{more}\n", lit(&format!("style(k{n}, "))));
    }
    out
}

// ---- the at_exponential_express extension ----------------------------------------------------------

/// What a theme seed (or alias, or extra key) takes.
fn seed_value(name: &str) -> &'static str {
    let name = theme::ALIASES.iter().find(|(alias, _)| *alias == name).map_or(name, |(_, seed)| seed);
    match name {
        "base" => "xmode",
        "bg" | "fg" | "card" | "primary" | "secondary" | "muted" | "accent" | "border" => "xcolor",
        "charts" => "xcharts",
        "radius" | "scale" | "stroke" => "XUNUM",
        "font" | "display" | "id" | "name" | "extends" => "string",
        "density" => "xdensity",
        "shadow" => "xshadow",
        "button" => "xbutton",
        "light" | "dark" => "xcolors",
        "tokens" | "fonts" | "recipes" => "xtmap",
        _ if theme::ALL_COLORS.contains(&name) => "xcolor",
        _ => "xtval",
    }
}

/// The values of the theme seeds that are a choice (`ext/theme.rs` keeps them private).
const THEME_CHOICES: &[(&str, &[&str])] = &[
    ("xmode", &["light", "dark"]),
    ("xdensity", &["compact", "default", "comfortable"]),
    ("xshadow", &["none", "soft", "strong"]),
    ("xbutton", &["rounded", "pill", "square"]),
];

/// The keyframe text's eases (`ext/motion.rs`, private there).
const KF_EASES: &[&str] = &["linear", "ease", "ease-in", "ease-out", "ease-in-out", "hold"];

fn alts(items: impl IntoIterator<Item = String>) -> String {
    let mut seen: Vec<String> = Vec::new();
    for i in items {
        if !seen.contains(&i) {
            seen.push(i);
        }
    }
    seen.join(" | ")
}

/// One style shorthand word without a state prefix, over `ext::style`'s table: the bare words, then
/// per key its prefix and what may follow it. A prefix names the first key that has it, as the
/// compiler's lookup does.
fn style_word() -> String {
    let mut out: Vec<String> = style::bare_words().map(|(w, _, _)| lit(w)).collect();
    let mut by_rest: Vec<(&str, Vec<String>)> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for k in style::KEYS {
        if seen.contains(&k.prefix) {
            continue;
        }
        seen.push(k.prefix);
        let grouped = k.group.is_some();
        let rest = match k.kind {
            style::Kind::Enum(values) => {
                let words = alts(values.iter().flat_map(|v| [lit(v.short), lit(v.value)]));
                out.push(format!("{} ({words})", lit(&format!("{}-", k.prefix))));
                continue;
            }
            style::Kind::Length if grouped => "XRLENG",
            style::Kind::Length => "XRLENN",
            style::Kind::Number if grouped => "XRNUMG",
            style::Kind::Number => "XRNUMN",
            style::Kind::Token if grouped => "XRTOKG",
            style::Kind::Token => "XRTOKN",
        };
        match by_rest.iter_mut().find(|(r, _)| *r == rest) {
            Some((_, prefixes)) => prefixes.push(lit(k.prefix)),
            None => by_rest.push((rest, vec![lit(k.prefix)])),
        }
    }
    for (rest, prefixes) in by_rest {
        out.push(format!("({}) {rest}", prefixes.join(" | ")));
    }
    alts(out)
}

/// The extension's rules.
fn express_rules() -> String {
    let states = alts(style::STATES.iter().map(|(s, _)| lit(s)));
    let mut seed_names: Vec<&str> = Vec::new();
    for n in theme::SEEDS.iter().chain(theme::ALIASES.iter().map(|(a, _)| a)).chain(theme::EXTRA).chain(theme::ALL_COLORS) {
        if !seed_names.contains(n) {
            seed_names.push(n);
        }
    }
    let targ = alts(seed_names.iter().map(|n| format!("{} {}", lit(&format!("{n}=")), seed_value(n))));
    let cname = alts(theme::ALL_COLORS.iter().map(|c| lit(c)));
    let mut r: Vec<(String, String)> = vec![
        ("xtheme".into(), "\"theme(\" (string | xtarg (\",\" ws xtarg){0,63}) \")\"".into()),
        ("xtarg".into(), targ),
        // at most 8
        ("xcharts".into(), format!("\"[\" xcolor{} \"]\"", " (\",\" ws xcolor)?".repeat(7))),
        // a colour literal, or the same in quotes; colour literals are valid nowhere else
        ("xcolor".into(), "XHEX | XQHEX".into()),
        ("XQHEX".into(), "\"\\\"\" XHEX \"\\\"\"".into()),
        ("xcolors".into(), "\"{\" xckv (\",\" ws xckv){0,63} \"}\"".into()),
        ("xckv".into(), "xcname \":\" ws xcolor".into()),
        ("xcname".into(), cname),
        ("xtval".into(), "XHEX | string | number | boolean | \"null\" | xtlist | xtmap".into()),
        ("xtlist".into(), "\"[\" (xtval (\",\" ws xtval){0,63})? \"]\"".into()),
        ("xtmap".into(), "\"{\" (key \":\" ws xtval (\",\" ws key \":\" ws xtval){0,63})? \"}\"".into()),
    ];
    for (name, values) in THEME_CHOICES {
        r.push(((*name).into(), alts(values.iter().map(|v| lit(&format!("\"{v}\""))))));
    }
    let hex = |class: &str| format!("\"#\"{} ({})?", format!(" {class}").repeat(6), [class; 2].join(" "));
    r.extend([
        ("xdel".into(), "\"del(\" (ident | abspath) \")\"".into()),
        ("xsval".into(), "XSWORDS | XCLASS".into()),
        ("XSWORDS".into(), "\"\\\"\" XSITEM (\" \" XSITEM){0,127} \"\\\"\"".into()),
        ("XSITEM".into(), "XSWORD | XCLASS".into()),
        ("XSWORD".into(), format!("(({states}) \":\")? XSBASE")),
        ("XSBASE".into(), style_word()),
        ("XRLENG".into(), "XNUM (\"%\" | \"px\")? | \"-auto\" | \"-\" XTOKNAME".into()),
        ("XRLENN".into(), "XNUM (\"%\" | \"px\")? | \"-auto\" | \"-\" XTOKDOT".into()),
        ("XRNUMG".into(), "XNUM | \"-\" XTOKNAME".into()),
        ("XRNUMN".into(), "XNUM | \"-\" XTOKDOT".into()),
        ("XRTOKG".into(), "\"-\" XTOKNAME".into()),
        ("XRTOKN".into(), "\"-\" XTOKDOT".into()),
        ("XTOKNAME".into(), "XTOKPART (\".\" XTOKPART){0,3}".into()),
        ("XTOKDOT".into(), "XTOKPART (\".\" XTOKPART){1,3}".into()),
        ("XUNUM".into(), "XDIGITS (\".\" XDIGITS)?".into()),
        ("XNUM".into(), "\"-\"? XUNUM".into()),
        ("XKF".into(), "\"\\\"\" XKLAYER (XKS? \";\" XKS? XKLAYER){0,31} \"\\\"\"".into()),
        ("XKLAYER".into(), "XKSHAPE (XKS? \"|\" XKS? XKTRACK){0,15}".into()),
        (
            "XKSHAPE".into(),
            [("circle", 3), ("ring", 4), ("rect", 5), ("star", 5)]
                .iter()
                .map(|(shape, n)| format!("{}{} XKS XKCOLOR", lit(shape), " XKS XNUM".repeat(*n)))
                .collect::<Vec<_>>()
                .join(" | "),
        ),
        (
            "XKTRACK".into(),
            "(\"scale\" | \"opacity\" | \"rotate\") XKS XKKEY (XKS XKKEY){1,63} (XKS XKEASE)? | \"move\" XKS XKMOVE (XKS XKMOVE){1,63} (XKS XKEASE)?".into(),
        ),
        ("XKKEY".into(), "XUNUM \":\" XNUM".into()),
        ("XKMOVE".into(), "XUNUM \":\" XNUM \",\" XNUM".into()),
        ("XKEASE".into(), alts(KF_EASES.iter().map(|e| lit(e)))),
        ("XKCOLOR".into(), "\"$color.\" XKTOK | XKHEX".into()),
        ("XKS".into(), "\" \"{1,8}".into()),
        ("XCLASS".into(), "\"k\" ([1-9] | [1-5] [0-9] | \"6\" [0-4])".into()),
        ("XDIGITS".into(), "[0-9]{1,20}".into()),
        ("XTOKPART".into(), "[A-Za-z] [A-Za-z0-9]{0,63}".into()),
        ("XKTOK".into(), "[A-Za-z0-9]{1,64}".into()),
        ("XHEX".into(), hex("[0-9a-fA-F]")),
        ("XKHEX".into(), hex("[0-9a-f]")),
    ]);
    r.into_iter().map(|(name, body)| format!("{name} ::= {body}\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The golden is gramtool's own generator (Niach/a2ui-gen-eui) over a
    /// PINNED copy of the extended catalog (`tests/express-eui.catalog.json`:
    /// the core catalog + `metadata.extensions.at_exponential_express =
    /// {"version": 1, "themeFunction": "setTheme"}`), so an eui catalog change
    /// never breaks this test; the build itself always generates from the
    /// catalog it carries ([`express_gbnf`]). To move the pin, in a gramtool
    /// checkout:
    ///
    /// ```sh
    /// jq '.metadata.extensions.at_exponential_express = {version: 1, themeFunction: "setTheme"}' \
    ///   apps/desktop/crates/eui-core/src/generated/express.catalog.json > crates/genui-local/tests/express-eui.catalog.json
    /// cargo run -p a2ui-gen-eui --no-default-features --example grammars -- \
    ///   crates/genui-local/tests/express-eui.catalog.json crates/genui-local/tests/express-eui.gbnf
    /// ```
    ///
    /// A mismatch = this port (or the pinned a2ui-express's style/theme
    /// tables) drifted from gramtool.
    #[test]
    fn equals_gramtools_generator() {
        let catalog: Value = serde_json::from_str(include_str!("../tests/express-eui.catalog.json")).unwrap();
        let golden = include_str!("../tests/express-eui.gbnf");
        let ours = gbnf(&catalog);
        if ours != golden {
            let at = ours.lines().zip(golden.lines()).position(|(a, b)| a != b);
            panic!("the GBNF differs from tests/express-eui.gbnf (first differing line: {at:?})");
        }
    }

    /// The build's own grammar comes from the catalog it carries, in the
    /// trained frame.
    #[test]
    fn the_build_grammar_is_the_carried_catalogs() {
        assert_eq!(express_gbnf(), trained_frame(&gbnf(extended_catalog())));
        assert!(express_gbnf().starts_with("root ::= "));
    }

    /// #EXP-2717: round 7's `gen7.gbnf` = gramtool's grammar with this one
    /// first rule changed (mint `~/genui-runs/r7/grammar/{gramtool-gen,gen7}.gbnf`).
    #[test]
    fn the_trained_frame_is_gen7s() {
        let golden = include_str!("../tests/express-eui.gbnf");
        let ours = trained_frame(golden);
        let (first, rest) = ours.split_once('\n').unwrap();
        assert_eq!(
            first,
            r#"root ::= "<a2ui>\n" xtheme "\n" (data "\n"){0,64} (xclasses "\n")? "root = " component "\n" (stmt "\n"){0,300} "</a2ui>""#
        );
        assert_eq!(rest, golden.split_once('\n').unwrap().1);
        assert!(!express_gbnf().contains("surface("), "the trained frame has no surface line");
        // A grammar without the extension keeps gramtool's frame.
        assert_eq!(trained_frame("root ::= \"<a2ui>\\nsurface(\\\"main\\\")\\n\" x\n"), "root ::= \"<a2ui>\\nsurface(\\\"main\\\")\\n\" x\n");
    }

    /// #EXP-2717: round 8's `crit8.gbnf` = the critique head + gen7 with
    /// its start rule renamed `a2ui`.
    #[test]
    fn the_critique_grammar_is_crit8s() {
        let g = critique_gbnf();
        let mut lines = g.lines();
        assert_eq!(lines.next(), Some(r#"root ::= "<critique>\n" critline{1,8} "</critique>\n" a2ui"#));
        assert_eq!(lines.next(), Some(r#"critline ::= "- " [^\n<]{1,200} "\n""#));
        assert_eq!(lines.next(), Some(express_gbnf().lines().next().unwrap().replacen("root ::= ", "a2ui ::= ", 1).as_str()));
        assert_eq!(lines.collect::<Vec<_>>(), express_gbnf().lines().skip(1).collect::<Vec<_>>());
        // One start rule: nothing else defines `root` or `a2ui`.
        assert_eq!(g.lines().filter(|l| l.starts_with("root ::=")).count(), 1);
        assert_eq!(g.lines().filter(|l| l.starts_with("a2ui ::=")).count(), 1);
    }

    #[test]
    fn the_extended_catalog_declares_the_extension() {
        let ext = extended_catalog().pointer("/metadata/extensions/at_exponential_express");
        assert_eq!(ext, Some(&extension_declaration()));
        // the core catalog's own extensions stay
        assert!(extended_catalog().pointer("/metadata/extensions/at_exponential_lite_catalog_id").is_some());
    }

    #[test]
    fn the_frame_and_the_flavour() {
        let g = express_gbnf();
        assert!(g.starts_with(r#"root ::= "<a2ui>\n" xtheme "\n" (data"#), "{}", &g[..200]);
        assert!(gbnf(extended_catalog()).starts_with(GRAMTOOL_FRAME));
        assert!(g.contains("xk1 ::= \"style(k1, \" XSWORDS \")\""));
        assert!(g.contains("\"s=\" xsval"));
    }

    #[test]
    fn a_catalog_without_the_extension_has_no_flavour() {
        let cat = serde_json::json!({
            "components": {
                "Box": {"properties": {"component": {"const": "Box"}, "style": {}, "gap": {"enum": ["sm", "md"]}, "children": {"$ref": "common_types.json#/$defs/ChildList"}}},
                "Empty": {"properties": {}}
            },
            "functions": {"a": {}, "abc": {}, "ab": {}}
        });
        let g = gbnf(&cat);
        assert!(g.contains(r#"fname ::= "abc" | "ab" | "a" | "@index""#), "{g}");
        assert!(g.contains(r#"enum1 ::= "\"sm\"" | "\"md\"""#), "{g}");
        assert!(g.contains(r#"u3 ::= enum1 | null2"#), "{g}");
        assert!(g.contains(r#"kw5 ::= "style=" anymap | "gap=" u3 | "children=" u4"#), "{g}");
        assert!(g.contains(r#"component ::= c6 | c8"#), "{g}");
        assert!(!g.contains("xtheme"));
        assert!(!g.contains("\"s=\""));
    }

    #[test]
    fn every_seed_has_its_own_values() {
        for seed in theme::SEEDS.iter().chain(theme::EXTRA).chain(theme::ALIASES.iter().map(|(a, _)| a)) {
            assert_ne!(seed_value(seed), "xtval", "{seed}");
        }
        for (name, _) in THEME_CHOICES {
            assert!(theme::SEEDS.iter().any(|s| seed_value(s) == *name), "{name}");
        }
    }
}
