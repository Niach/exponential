//! The surface DATA MODEL and A2UI's dynamic values: a prop may be a `{path}`
//! binding (a JSON Pointer into the model, relative inside a template item)
//! or a `{call, args}` client function; `resolve_value` turns a prop tree
//! into literals for one pass. Round 1 (docs/round-1-contract.md §1): the
//! BIND pass of `src/dynamic.ts` — [`bind_tree`] (props resolved along their
//! schema with DATA props verbatim, styles, recipe props and `accessibility`
//! resolved at any depth, falsy `visible` dropped, `$string.<id>` through the
//! surface's table, row-scoped slots left for [`bind_row_slot`]) and
//! [`run_action`] (evaluate, then `set`, then the event);
//! `fixtures/bind-time.json` locks both. The function table
//! = the core functions (`expr::core_function`) + the basic catalog's
//! `and`/`or`/`not` under the 1.0 coercion + the validators and formatters.
//!
//! Round 9 §6.5: [`evaluate_call`] is the ONE routing of a call: `@index`,
//! the resolved catalog, the args, a catalog function, else the host's
//! [`ResolveContext::route`]. §6.8: a failure resolves to `null` and goes to
//! the innermost [`FailureScope`].

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::catalog::CORE_CATALOG_ID;
use crate::expr::{coerce_boolean, present_opt};
use crate::format::Formatter;
use crate::json;
use crate::limits;
use crate::strings::{resolve_string, StringTable};
use crate::catalog::CatalogView;
use crate::types::{ComponentDef, DefSchema, PropSchema, UiNode};

pub use crate::expr::{is_binding, is_call, is_dynamic};

fn unescape(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

/// A pointer's tokens; `` and `/` are the whole model.
pub fn pointer_tokens(pointer: &str) -> Vec<String> {
    if pointer.is_empty() || pointer == "/" {
        return Vec::new();
    }
    pointer.strip_prefix('/').unwrap_or(pointer).split('/').map(unescape).collect()
}

/// `path` made absolute against a template scope (`/items/3`): `/a/b`
/// stays, `b/c` joins the scope, `` (empty) is the scope itself.
pub fn absolute_path(path: &str, scope: &str) -> String {
    if path.starts_with('/') {
        return path.to_string();
    }
    if path.is_empty() {
        return scope.to_string();
    }
    format!("{scope}/{path}")
}

pub fn get_pointer<'a>(data: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer.is_empty() || pointer == "/" {
        return Some(data);
    }
    // VAPP-132: [`pointer_tokens`] without its allocations (a read per
    // bound item); a token is unescaped only when it holds a `~`.
    let mut cur = data;
    for raw in pointer.strip_prefix('/').unwrap_or(pointer).split('/') {
        let token: std::borrow::Cow<str> = if raw.contains('~') { unescape(raw).into() } else { raw.into() };
        let token = token.as_ref();
        cur = match cur {
            Value::Array(items) => items.get(read_index(token, items.len())?)?,
            Value::Object(map) => map.get(token)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// The element a token READS in an array of `len` items: digits only (the
/// tokens [`array_index`] writes; never `+1`), and `-` = the LAST element,
/// the one an append (`-`) just landed on: a landed write reads back
/// (EXP-1385, `fixtures/pointer.json`; RFC 6901 leaves `-` to the application).
fn read_index(token: &str, len: usize) -> Option<usize> {
    if token == "-" {
        return len.checked_sub(1);
    }
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    token.parse::<usize>().ok()
}

/// A pointer's tokens for a WRITE (`` and `/` = the whole model), or the
/// limit it breaks (`maxPointerBytes`, `maxPointerSegments`).
pub fn write_tokens(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.len() > limits::MAX_POINTER_BYTES {
        return Err(format!("data: pointer longer than {} bytes", limits::MAX_POINTER_BYTES));
    }
    if pointer.is_empty() || pointer == "/" {
        return Ok(Vec::new());
    }
    let body = pointer.strip_prefix('/').unwrap_or(pointer);
    if body.split('/').count() > limits::MAX_POINTER_SEGMENTS {
        return Err(format!("data: pointer has more than {} segments", limits::MAX_POINTER_SEGMENTS));
    }
    Ok(body.split('/').map(unescape).collect())
}

/// The index a token names in an array of `len` items: digits up to `len`
/// (`len` and `-` append), else the refusal (JSON Pointer: never a gap,
/// never a key). `src/dynamic.ts arrayIndex`.
fn array_index(token: &str, len: usize) -> Result<usize, String> {
    if token == "-" {
        return Ok(len);
    }
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("data: {} is not an array index", Value::String(token.to_string())));
    }
    match token.parse::<usize>() {
        Ok(i) if i <= len => Ok(i),
        _ => Err(format!("data: index {token} is past the end of the array ({len} items)")),
    }
}

/// Set (or remove with `None`) the value at `pointer`, creating OBJECTS on
/// the way (the TS `writePointer`); an array takes an index up to its
/// length (`length` and `-` append). VAPP-103: refused (data unchanged):
/// a pointer past `maxPointerBytes` / `maxPointerSegments`, a non-index
/// token or an index past the end of an array. Iterative: any depth.
pub fn set_pointer(data: &mut Value, pointer: &str, value: Option<Value>) -> Result<(), String> {
    let tokens = write_tokens(pointer)?;
    let Some((last, path)) = tokens.split_last() else {
        *data = value.unwrap_or_else(|| Value::Object(Map::new()));
        return Ok(());
    };
    // Check first: a refusal may only come from an EXISTING array, and the
    // walk below creates containers (fresh ones are objects).
    let mut probe = Some(&*data);
    for token in &tokens {
        match probe {
            Some(Value::Array(items)) => {
                let i = array_index(token, items.len())?;
                probe = items.get(i);
            }
            Some(Value::Object(map)) => probe = map.get(token),
            _ => break,
        }
    }
    let mut cur = data;
    for token in path {
        if !(cur.is_object() || cur.is_array()) {
            *cur = Value::Object(Map::new());
        }
        cur = match cur {
            Value::Array(items) => {
                let i = array_index(token, items.len())?;
                if i == items.len() {
                    items.push(Value::Null);
                }
                &mut items[i]
            }
            Value::Object(map) => map.entry(token.clone()).or_insert(Value::Null),
            _ => unreachable!(),
        };
    }
    if !(cur.is_object() || cur.is_array()) {
        *cur = Value::Object(Map::new());
    }
    match cur {
        Value::Array(items) => {
            let i = array_index(last, items.len())?;
            match value {
                None => {
                    if i < items.len() {
                        items.remove(i);
                    }
                }
                Some(v) if i == items.len() => items.push(v),
                Some(v) => items[i] = v,
            }
        }
        Value::Object(map) => match value {
            None => {
                map.remove(last);
            }
            Some(v) => {
                map.insert(last.clone(), v);
            }
        },
        _ => unreachable!(),
    }
    Ok(())
}

/// More changed fields in one array item: the item changed whole.
const ITEM_FIELDS: usize = 4;

/// #EXP-2457: the pointers under `base` where `new` differs from `old`,
/// each as deep as the difference goes (an object's key added, removed or
/// changed; an array's item at the same length; anything else whole: an
/// array whose length moved, keys reordered, another type, a scalar). A
/// container with more than `per_container` differences (an array item:
/// more than [`ITEM_FIELDS`]) counts as changed whole.
pub(crate) fn changed_pointers(old: &Value, new: &Value, base: &str, out: &mut Vec<String>, per_container: usize) {
    // #PERF-31: an equal subtree (keys in the same order) changes nothing:
    // no pointer is formatted for it (a host re-sending its whole document
    // after one row moved walked and named every node of it).
    if same(old, new) {
        return;
    }
    let from = out.len();
    let key = |k: &str| format!("{base}/{}", k.replace('~', "~0").replace('/', "~1"));
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            // Keys in another order lay out in another order (source order).
            if !a.keys().filter(|k| b.contains_key(*k)).eq(b.keys().filter(|k| a.contains_key(*k))) {
                out.push(base.to_string());
                return;
            }
            for (k, v) in a {
                match b.get(k) {
                    Some(w) => changed_pointers(v, w, &key(k), out, per_container),
                    None => out.push(key(k)),
                }
            }
            out.extend(b.keys().filter(|k| !a.contains_key(*k)).map(|k| key(k)));
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (v, w)) in a.iter().zip(b).enumerate() {
                let at = format!("{base}/{i}");
                let item = out.len();
                changed_pointers(v, w, &at, out, per_container);
                // An item another one moved into: that item whole.
                if out.len() - item > ITEM_FIELDS {
                    out.truncate(item);
                    out.push(at);
                }
            }
        }
        _ if old == new => {}
        _ => out.push(base.to_string()),
    }
    if out.len() - from > per_container {
        out.truncate(from);
        out.push(base.to_string());
    }
}

/// #PERF-31: `a == b` with every object's keys in the same order (the
/// order [`changed_pointers`] lays out by; `Value`'s own `==` ignores it).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().zip(b).all(|((ka, va), (kb, vb))| ka == kb && same(va, vb)),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(va, vb)| same(va, vb)),
        _ => a == b,
    }
}

/// What `resolve_value` needs.
#[derive(Clone, Copy)]
pub struct ResolveContext<'a> {
    pub data: &'a Value,
    /// The template item's pointer, for relative paths.
    pub scope: &'a str,
    /// The surface's built-in string table: a `$string.<id>` value resolves
    /// through it (`None` = left as written).
    pub strings: Option<&'a StringTable>,
    /// A value standing in for a pointer prefix (a literal Table row is the
    /// data scope of its slot cells): `(prefix, value)`.
    pub overlay: Option<(&'a str, &'a Value)>,
    /// A LITERAL item that is not in the data model (a Table row of literal
    /// `rows`, the TS `DataScope.item`): relative paths read inside it,
    /// absolute ones still the data, and a relative `set` writes nothing.
    pub item: Option<&'a Value>,
    /// #EDE-264: the EVENT's payload while an action resolves (`fire`): a
    /// relative path whose first key the payload carries reads inside it
    /// (`fn(value=$value)` on a Menu `select`), any other one reads the
    /// scope as before (the TS `DataScope.event`).
    pub event: Option<&'a Value>,
    /// The catalog whose prop schemas decide which props are DATA
    /// ([`bind_tree`]); `None` = the core catalog.
    pub view: Option<&'a CatalogView>,
    /// Round 2: the surface's formatter (`SurfaceSettings.locale` + the
    /// host's zone); the format functions run through it. `None` = the
    /// English fallback ([`crate::format::ENGLISH`]).
    pub formatter: Option<&'a dyn Formatter>,
    /// The clock (epoch ms) `formatRelativeTime` reads without a `now`
    /// argument; `None` = the wall clock.
    pub now: Option<f64>,
    /// Round 9 §6.2: the innermost template item's index (a Table row's);
    /// `None` = read it from `scope`'s last token.
    pub index: Option<usize>,
    /// Round 9 §5.5: the surface's default catalog (a call's own `catalogId`
    /// wins); `None` = the core.
    pub catalog_id: Option<&'a str>,
    /// Round 9 §5.5: the router's available catalog ids (`None` = no check).
    pub available: Option<&'a [String]>,
    /// Round 9 §6.4: `Reactive` (bindings, visible, accessibility, checks)
    /// or `Action` (a press: effects may run).
    pub position: Position,
    /// Round 9 §6.5: the host's routing of a name that is no local catalog
    /// function (policy, registered host functions, the agent channel).
    pub route: Option<&'a dyn Fn(RoutedCall) -> RouteAnswer>,
    /// Round 9 §6.8: a failed evaluation (the host sends it).
    pub on_error: Option<&'a dyn Fn(&Failure)>,
    /// #PERF-15: every data pointer read goes here (the build's binding
    /// dependents: a data write rebuilds only their subtrees).
    pub reads: Option<&'a std::cell::RefCell<Vec<String>>>,
}

/// Round 9 §6.4: where a call is evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Position {
    #[default]
    Reactive,
    Action,
    /// §6.9: a `callRendererFunction`: every call obeys the agent caller
    /// boundary.
    Agent,
}

/// Round 9 §6.8: why an evaluation failed, as the error the renderer sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub code: String,
    pub message: String,
    /// A routed call's id (the error then names it instead of the surface).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_call_id: Option<String>,
    /// `/components/<authored id>`, once a surface placed it (§6.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Failure {
    pub fn new(code: &str, message: impl Into<String>) -> Failure {
        Failure { code: code.to_string(), message: message.into(), function_call_id: None, path: None }
    }
}

/// Round 9 §6.5: a call the host routes (a host, host-prefixed or unknown name).
#[derive(Debug, Clone, PartialEq)]
pub struct RoutedCall {
    pub name: String,
    pub catalog_id: String,
    pub args: Map<String, Value>,
    pub position: Position,
}

/// The host's answer: a value (a local run, a settled agent answer, the
/// pending placeholder) or a failure.
pub type RouteAnswer = Result<Value, Failure>;

const EXPRESSION_ERROR: &str = "EXPRESSION_ERROR";
const UNKNOWN_FUNCTION: &str = "UNKNOWN_FUNCTION";
const INVALID_FUNCTION_CALL: &str = "INVALID_FUNCTION_CALL";

impl<'a> ResolveContext<'a> {
    pub fn new(data: &'a Value, scope: &'a str) -> ResolveContext<'a> {
        ResolveContext { data, scope, strings: None, overlay: None, item: None, event: None, view: None, formatter: None, now: None, index: None, catalog_id: None, available: None, position: Position::Reactive, route: None, on_error: None, reads: None }
    }

    /// The surface's default catalog and the router's available set (§5.5).
    pub fn with_catalog(self, catalog_id: &'a str, available: Option<&'a [String]>) -> ResolveContext<'a> {
        ResolveContext { catalog_id: Some(catalog_id), available, ..self }
    }

    /// An explicit item index (a Table row, §6.2).
    pub fn with_index(self, index: usize) -> ResolveContext<'a> {
        ResolveContext { index: Some(index), ..self }
    }

    pub fn with_position(self, position: Position) -> ResolveContext<'a> {
        ResolveContext { position, ..self }
    }

    pub fn with_route(self, route: &'a dyn Fn(RoutedCall) -> RouteAnswer) -> ResolveContext<'a> {
        ResolveContext { route: Some(route), ..self }
    }

    pub fn with_on_error(self, on_error: &'a dyn Fn(&Failure)) -> ResolveContext<'a> {
        ResolveContext { on_error: Some(on_error), ..self }
    }

    /// `@index`: the explicit index, else the trailing index of the item
    /// scope (`/rows/3` = 3); `None` = outside any item.
    pub fn item_index(&self) -> Option<usize> {
        self.index.or_else(|| {
            let last = self.scope.rsplit('/').next()?;
            (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())).then(|| last.parse().ok()).flatten()
        })
    }

    /// Format through the surface's formatter (see [`ResolveContext::formatter`]).
    pub fn with_formatter(self, formatter: &'a dyn Formatter) -> ResolveContext<'a> {
        ResolveContext { formatter: Some(formatter), ..self }
    }

    /// A fixed clock for `formatRelativeTime` (fixtures, a host re-binding
    /// once a minute).
    pub fn with_now(self, now_ms: f64) -> ResolveContext<'a> {
        ResolveContext { now: Some(now_ms), ..self }
    }

    /// The formatter in effect.
    pub fn formatter(&self) -> &'a dyn Formatter {
        self.formatter.unwrap_or(&crate::format::ENGLISH)
    }

    /// Relative paths read inside `item` (see [`ResolveContext::item`]).
    pub fn with_item(self, item: &'a Value) -> ResolveContext<'a> {
        ResolveContext { item: Some(item), ..self }
    }

    /// #EDE-264: an action's relative paths read the event's payload first
    /// (see [`ResolveContext::event`]).
    pub fn with_event(self, payload: &'a Value) -> ResolveContext<'a> {
        ResolveContext { event: Some(payload), ..self }
    }

    /// Bind against an extended catalog (its components' prop schemas).
    pub fn with_view(self, view: &'a CatalogView) -> ResolveContext<'a> {
        ResolveContext { view: Some(view), ..self }
    }

    /// The value a binding path names: inside the literal item for a
    /// relative path under an item scope, else at its absolute pointer.
    pub fn read_path(&self, path: &str) -> Option<&'a Value> {
        if let Some(event) = self.event.filter(|_| !path.is_empty() && !path.starts_with('/')) {
            let first = path.split('/').next().unwrap_or_default().replace("~1", "/").replace("~0", "~");
            if event.as_object().is_some_and(|o| o.contains_key(&first)) {
                return get_pointer(event, &format!("/{path}"));
            }
        }
        if !path.starts_with('/') {
            if let Some(item) = self.item {
                return if path.is_empty() { Some(item) } else { get_pointer(item, &format!("/{path}")) };
            }
        }
        self.read(&absolute_path(path, self.scope))
    }

    /// #PERF-15: record every pointer read into `reads`.
    pub fn with_reads(self, reads: &'a std::cell::RefCell<Vec<String>>) -> ResolveContext<'a> {
        ResolveContext { reads: Some(reads), ..self }
    }

    pub fn with_strings(self, strings: &'a StringTable) -> ResolveContext<'a> {
        ResolveContext { strings: Some(strings), ..self }
    }

    pub fn with_overlay(self, prefix: &'a str, value: &'a Value) -> ResolveContext<'a> {
        ResolveContext { overlay: Some((prefix, value)), ..self }
    }

    /// The value at an absolute pointer (through the overlay when it names
    /// the overlay's prefix).
    pub fn read(&self, pointer: &str) -> Option<&'a Value> {
        if let Some(reads) = self.reads {
            reads.borrow_mut().push(pointer.to_string());
        }
        if let Some((prefix, value)) = self.overlay {
            if let Some(rest) = pointer.strip_prefix(prefix) {
                if rest.is_empty() || rest.starts_with('/') {
                    return get_pointer(value, rest);
                }
            }
        }
        get_pointer(self.data, pointer)
    }
}


fn num(v: Option<&Value>) -> f64 {
    v.map(json::to_number).unwrap_or(f64::NAN)
}

/// `textOf`: a value as text (null → `""`, an object or array as JSON).
fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(v @ (Value::Object(_) | Value::Array(_))) => serde_json::to_string(v).unwrap_or_default(),
        Some(v) => json::to_js_string(v),
    }
}

/// The basic `formatString`: `${<pointer>}` (absolute, or relative to the
/// scope), `${@index()}` (§6.2) and `${fn(name: value)}`, a call of the
/// catalog the enclosing call resolved to (`format_template.rs`).
fn interpolate(text: &str, catalog: &str, ctx: &ResolveContext) -> Value {
    use crate::format_template::{parse_template, TemplatePart, MALFORMED_TEMPLATE};
    let mut out = String::new();
    for part in parse_template(text, catalog) {
        match part {
            TemplatePart::Text(t) => out.push_str(&t),
            TemplatePart::Path(path) => {
                if let Some(v) = ctx.read_path(&path) {
                    out.push_str(&crate::format::display_string(v));
                }
            }
            TemplatePart::Malformed => {
                ctx.fail(Failure::new(EXPRESSION_ERROR, MALFORMED_TEMPLATE));
                return Value::Null;
            }
            TemplatePart::Call(call) => {
                // Outside a template an index prints nothing.
                if call["@call"] == crate::functions::INDEX_FUNCTION && ctx.item_index().is_none() {
                    continue;
                }
                let before = ctx.failed();
                let value = evaluate_call_in(&call, ctx);
                if !before && ctx.failed() {
                    return Value::Null;
                }
                if let Some(v) = value {
                    out.push_str(&crate::format::display_string(&v));
                }
            }
        }
    }
    Value::String(out)
}

/// ECMAScript `\\s`.
fn is_js_space(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `/^[^\s@]+@[^\s@]+\.[^\s@]+$/`
fn is_email(v: &str) -> bool {
    if v.chars().any(is_js_space) {
        return false;
    }
    let Some((local, domain)) = v.split_once('@') else { return false };
    if local.is_empty() || domain.contains('@') {
        return false;
    }
    let chars: Vec<char> = domain.chars().collect();
    chars.len() >= 3 && chars[1..chars.len() - 1].contains(&'.')
}

/// The function table: the six format functions through the context's
/// formatter (round 2), the core functions, then the client functions of
/// the basic catalog (`and`/`or`/`not`/`required` with the core
/// truthiness, `src/dynamic.ts LOGIC_FUNCTIONS`). `None` = unknown function
/// or an undefined result.
pub fn call_function(name: &str, args: &Map<String, Value>, ctx: &ResolveContext) -> Option<Value> {
    if let Some(result) = crate::format::call_format_function(name, args, ctx.formatter(), ctx.now.unwrap_or_else(crate::format::now_ms)) {
        return result;
    }
    // VAPP-191: the expression functions, on the surface clock and in the
    // surface (team) zone (the formatter's offset).
    if crate::cel::CALL_NAMES.contains(&name) {
        let formatter = ctx.formatter();
        let offset = move |ms: f64| formatter.offset_minutes(ms);
        let env = crate::cel::ExpressionEnv { now: ctx.now, offset: Some(&offset), max_steps: None };
        if let Some(result) = crate::cel::call_expression_function(name, args, &env) {
            return result;
        }
    }
    if let Some(result) = crate::expr::core_function(name, args) {
        return result;
    }
    let a = |k: &str| args.get(k);
    let bound = |k: &str| a(k).filter(|v| !v.is_null());
    let within = |n: f64| bound("min").is_none_or(|m| n >= json::to_number(m)) && bound("max").is_none_or(|m| n <= json::to_number(m));
    Some(match name {
        "required" => validation(present_opt(a("value")) && !a("value").and_then(Value::as_array).is_some_and(Vec::is_empty)),
        // Round 9 §9.3: the hand-written dialect; a refused pattern or a
        // match past the step cap FAILS the evaluation (EXPRESSION_ERROR).
        "regex" => match crate::regex::regex_step_count(a("value").unwrap_or(&Value::Null), a("pattern").unwrap_or(&Value::Null)) {
            Ok((ok, _)) => validation(ok),
            Err(message) => {
                if a("default").is_some() {
                    return None;
                }
                ctx.fail(Failure::new(EXPRESSION_ERROR, message));
                Value::Null
            }
        },
        "length" => validation(within(text_of(a("value")).chars().count() as f64)),
        "numeric" => {
            let blank = a("value").and_then(Value::as_str).is_some_and(|v| v.trim_matches(is_js_space).is_empty());
            let n = if blank { f64::NAN } else { num(a("value")) };
            validation(n.is_finite() && within(n))
        }
        "email" => validation(is_email(&text_of(a("value")))),
        "formatString" => interpolate(&text_of(a("value")), ctx.catalog_id.filter(|c| !c.is_empty()).unwrap_or(CORE_CATALOG_ID), ctx),
        // Round 9 §6.7: DynamicBoolean args under the 1.0 coercion table.
        "and" => Value::Bool(a("values").and_then(Value::as_array).is_some_and(|v| v.iter().all(|x| coerce_boolean(Some(x))))),
        "or" => Value::Bool(a("values").and_then(Value::as_array).is_some_and(|v| v.iter().any(|x| coerce_boolean(Some(x))))),
        "not" => Value::Bool(!coerce_boolean(a("value"))),
        _ => return None,
    })
}


/// Round 9 §6.6: a validator's answer, EXACTLY `{"valid": <bool>}`.
pub fn validation(valid: bool) -> Value {
    let mut m = Map::new();
    m.insert("valid".into(), Value::Bool(valid));
    Value::Object(m)
}

/// Round 9 §6.6: one `CheckRule` evaluated to its ValidationResult.
/// `true` → `{valid: true}`; `false` (or anything the coercion makes false)
/// → `{valid: false, message?, severity: "error"}`; a ValidationResult as
/// is, its `message` filled from the rule, `severity` defaulted; a failed
/// evaluation → `{valid: false, message: rule.message ?? <failure>, severity}`.
pub fn evaluate_check(rule: &Value, ctx: &ResolveContext) -> Value {
    let (value, failure) = match rule.get("condition") {
        Some(c) => resolve_with_failure(c, ctx),
        None => (None, None),
    };
    if let (Some(failure), Some(report)) = (&failure, ctx.on_error) {
        report(failure);
    }
    check_result(value.as_ref(), rule.get("message"), failure.as_ref())
}

/// Round 9 §6.6: a check's RESOLVED condition → its ValidationResult
/// (`failure` = the condition failed, §6.8).
pub fn check_result(condition: Option<&Value>, message: Option<&Value>, failure: Option<&Failure>) -> Value {
    let message = message.filter(|m| m.is_string()).cloned();
    let fail = |message: Option<Value>| {
        let mut m = Map::new();
        m.insert("valid".into(), Value::Bool(false));
        if let Some(message) = message {
            m.insert("message".into(), message);
        }
        m.insert("severity".into(), Value::String("error".into()));
        Value::Object(m)
    };
    if let Some(failure) = failure {
        return fail(message.or_else(|| Some(Value::String(failure.message.clone()))));
    }
    if let Some(Value::Object(o)) = condition {
        if let Some(valid) = o.get("valid").and_then(Value::as_bool) {
            if valid {
                return Value::Object(o.clone());
            }
            let mut out = o.clone();
            if !matches!(out.get("message"), Some(m) if !m.is_null()) {
                if let Some(message) = message {
                    out.insert("message".into(), message);
                }
            }
            if !out.contains_key("severity") {
                out.insert("severity".into(), Value::String("error".into()));
            }
            return Value::Object(out);
        }
    }
    if coerce_boolean(condition) {
        validation(true)
    } else {
        fail(message)
    }
}

/// Round 9 §6.6: the ONE result a field shows: the first failing `error`,
/// else the first `warning`, else the first `info`.
pub fn shown_result(results: &[Value]) -> Option<&Value> {
    ["error", "warning", "info"].iter().find_map(|severity| results.iter().find(|r| check_failed(r) && check_severity(r) == *severity))
}

/// Round 9 §6.6 (TS `fieldChecks`): every failing `error` message in checks
/// order, and the ONE message the field paints. A failing result without a
/// message reads `fallback` ($string.checkFailed).
pub fn field_checks(results: &[Value], text: impl Fn(&Value) -> String) -> (Vec<String>, Option<crate::layout_tree::FieldMessage>) {
    let errors = results.iter().filter(|r| check_failed(r) && check_severity(r) == "error").map(&text).collect();
    let shown = shown_result(results).map(|r| crate::layout_tree::FieldMessage { severity: check_severity(r).to_string(), message: text(r) });
    (errors, shown)
}

/// Do RESOLVED `checks` hold a failing `error`? (A Button's `disabled`.)
pub fn checks_block(checks: Option<&Value>) -> bool {
    checks.and_then(Value::as_array).is_some_and(|checks| {
        checks.iter().filter(|c| c.get("condition").is_some()).any(|c| {
            let r = check_result(c.get("condition"), c.get("message"), None);
            check_failed(&r) && check_severity(&r) == "error"
        })
    })
}

/// Is a ValidationResult failing? (`valid` false.)
pub fn check_failed(result: &Value) -> bool {
    result.get("valid") != Some(&Value::Bool(true))
}

/// A failing result's severity (`error` when absent or unknown).
pub fn check_severity(result: &Value) -> &str {
    match result.get("severity").and_then(Value::as_str) {
        Some(s @ ("warning" | "info")) => s,
        _ => "error",
    }
}

thread_local! {
    static FAILURES: std::cell::RefCell<Vec<Option<Failure>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Round 9 §6.8: collects the FIRST failure of the evaluations run inside
/// it. Nested scopes each see their own.
pub struct FailureScope(());

impl FailureScope {
    pub fn new() -> Self {
        FAILURES.with(|f| f.borrow_mut().push(None));
        FailureScope(())
    }

    /// Run `f` inside the scope.
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        f()
    }

    /// The first failure recorded (and closes the scope).
    pub fn take(self) -> Option<Failure> {
        let out = FAILURES.with(|f| f.borrow_mut().pop().flatten());
        std::mem::forget(self);
        out
    }
}

impl Default for FailureScope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FailureScope {
    fn drop(&mut self) {
        FAILURES.with(|f| {
            f.borrow_mut().pop();
        });
    }
}

impl ResolveContext<'_> {
    /// Record an evaluation failure (§6.8) in the innermost [`FailureScope`]
    /// (the first one wins).
    pub fn fail(&self, failure: Failure) {
        FAILURES.with(|f| {
            if let Some(slot) = f.borrow_mut().last_mut() {
                slot.get_or_insert(failure);
            }
        });
    }

    fn failed(&self) -> bool {
        FAILURES.with(|f| f.borrow().last().is_some_and(Option::is_some))
    }
}

/// `fail`: a call with a `default` shows it instead of failing (VAPP-195).
fn failed_call(failure: Failure, args: Option<&Map<String, Value>>, ctx: &ResolveContext) -> Option<Value> {
    if let Some(default) = args.and_then(|a| a.get("default")) {
        return Some(default.clone());
    }
    ctx.fail(failure);
    Some(Value::Null)
}

/// #EXP-2457: the data pointer a `len` arg reads when it is a plain
/// binding into the data model (not the event, not a template item value).
fn length_read(arg: &Value, ctx: &ResolveContext) -> Option<String> {
    ctx.reads?;
    let obj = arg.as_object().filter(|o| o.len() == 1)?;
    let path = obj.get("@path")?.as_str()?;
    if !path.starts_with('/') {
        if ctx.item.is_some() {
            return None;
        }
        if let Some(event) = ctx.event.filter(|_| !path.is_empty()) {
            let first = path.split('/').next().unwrap_or_default().replace("~1", "/").replace("~0", "~");
            if event.as_object().is_some_and(|o| o.contains_key(&first)) {
                return None;
            }
        }
    }
    Some(absolute_path(path, ctx.scope))
}

/// Round 9 §6.5: one call evaluated: `@index`, a catalog function of the
/// resolved catalog, else the host's route. A failure is `null` plus the
/// [`FailureScope`]'s failure. `None` = undefined.
fn evaluate_call_in(call: &Value, ctx: &ResolveContext) -> Option<Value> {
    let name = call["@call"].as_str().unwrap_or("");
    let reactive = ctx.position == Position::Reactive;
    let raw_args = call.get("args").and_then(Value::as_object);
    // 1. `@index`: the innermost template item's index + offset.
    if name == crate::functions::INDEX_FUNCTION {
        let offset = raw_args.and_then(|a| a.get("offset")).map_or(Some(json::number(0.0)), |o| resolve_in(o, ctx));
        let Some(index) = ctx.item_index() else {
            return failed_call(Failure::new(EXPRESSION_ERROR, "@index outside a template"), None, ctx);
        };
        let offset = offset.as_ref().map_or(0.0, json::to_number);
        return Some(json::number(index as f64 + if offset.is_nan() { 0.0 } else { offset }));
    }
    if ctx.position == Position::Agent {
        if let Some(refused) = crate::functions::agent_call_refusal(name) {
            return failed_call(Failure::new(INVALID_FUNCTION_CALL, refused), None, ctx);
        }
    }
    // 2. The call's catalog: its own, else the surface default.
    let own = call.get("catalogId").and_then(Value::as_str);
    let catalog = own.or(ctx.catalog_id).filter(|c| !c.is_empty()).unwrap_or(CORE_CATALOG_ID);
    if ctx.available.is_some_and(|ids| !ids.iter().any(|id| id == catalog)) {
        return failed_call(Failure::new(EXPRESSION_ERROR, format!("catalog {catalog} is not available")), None, ctx);
    }
    // 3. The args, at any depth; a failing arg fails the call.
    let before = ctx.failed();
    let mut args = Map::new();
    // #EXP-2457: `len` of a bound array reads its length alone.
    let shape = (name == "len").then(|| length_read(raw_args?.get("value")?, ctx)).flatten();
    let quiet = ResolveContext { reads: None, ..*ctx };
    for (k, v) in raw_args.into_iter().flatten() {
        let ctx = if shape.is_some() && k == "value" { &quiet } else { ctx };
        if let Some(r) = resolve_in(v, ctx) {
            args.insert(k.clone(), r);
        }
    }
    if let (Some(pointer), Some(reads)) = (shape, ctx.reads) {
        reads.borrow_mut().push(crate::layout_tree::shape_read(&pointer, &[]));
    }
    if !before && ctx.failed() {
        return Some(Value::Null);
    }
    // A var bound to nothing (a row's missing optional field) reads null in
    // the expression, never an unknown name (spec §4.2, expressions.json).
    if name == "expr" {
        if let (Some(raw), Some(Value::Object(vars))) = (raw_args.and_then(|a| a.get("vars")).and_then(Value::as_object), args.get_mut("vars")) {
            for k in raw.keys() {
                vars.entry(k.clone()).or_insert(Value::Null);
            }
        }
    }
    let effect = crate::functions::is_effect_function(name);
    // 4. A catalog function of the resolved catalog.
    // §5.5: a reduced tree is core vocabulary: the map and the macros emit core
    // functions, so a call without its own catalog on a basic surface reads
    // the core's table; `catalog` stays basic on the wire (routed calls).
    let table = if own.is_none() && crate::functions::is_basic_catalog(catalog) { CORE_CATALOG_ID } else { catalog };
    if crate::functions::declared_function(table, name).is_some() {
        if reactive && effect {
            return failed_call(Failure::new(EXPRESSION_ERROR, format!("{name} cannot run in a binding")), None, ctx);
        }
        if name == "formatString" {
            return Some(interpolate(&text_of(args.get("value")), catalog, ctx));
        }
        if !effect {
            return call_function(name, &args, ctx).or_else(|| args.get("default").cloned());
        }
        // `set`, `bind`, `openUrl` in an action: the host runs them.
    }
    // 5. Any other name: a host function, a host-prefixed name, an agent function.
    if reactive && (crate::functions::is_host_function_name(name) || effect) {
        return failed_call(Failure::new(EXPRESSION_ERROR, format!("{name} cannot run in a binding")), None, ctx);
    }
    if let Some(route) = ctx.route {
        return match route(RoutedCall { name: name.to_string(), catalog_id: catalog.to_string(), args: args.clone(), position: ctx.position }) {
            Ok(value) => Some(value),
            Err(failure) => failed_call(failure, Some(&args), ctx),
        };
    }
    failed_call(Failure::new(UNKNOWN_FUNCTION, format!("no function {name}")), Some(&args), ctx)
}

/// Round 9 §6.5: one call evaluated, with its failure.
pub fn evaluate_call(call: &Value, ctx: &ResolveContext) -> (Option<Value>, Option<Failure>) {
    let scope = FailureScope::new();
    let value = scope.run(|| evaluate_call_in(call, ctx));
    (value, scope.take())
}

/// [`resolve_value`] that also answers the first failure (§6.8).
pub fn resolve_with_failure(value: &Value, ctx: &ResolveContext) -> (Option<Value>, Option<Failure>) {
    let scope = FailureScope::new();
    let out = scope.run(|| resolve_in(value, ctx));
    (out, scope.take())
}

/// A prop or style value with its bindings and calls resolved at ANY depth
/// (`resolveDynamic`). Plain objects recurse (a check's `condition`, a menu
/// item's label; round 9 §3.2: a literal object's `@@` keys lose one `@`);
/// `$string.<id>` strings resolve through the context's table. A failing
/// call resolves to `null` and its failure goes to [`ResolveContext::on_error`].
/// `None` = undefined.
pub fn resolve_value(value: &Value, ctx: &ResolveContext) -> Option<Value> {
    let (out, failure) = resolve_with_failure(value, ctx);
    if let (Some(failure), Some(report)) = (failure, ctx.on_error) {
        report(&failure);
    }
    out
}

fn resolve_in(value: &Value, ctx: &ResolveContext) -> Option<Value> {
    if is_binding(value) {
        return ctx.read_path(value["@path"].as_str().unwrap_or("")).cloned();
    }
    if is_call(value) {
        return evaluate_call_in(value, ctx);
    }
    match value {
        Value::String(s) if ctx.strings.is_some() => Some(Value::String(resolve_string(s, ctx.strings.expect("strings")).to_string())),
        Value::Array(items) => Some(Value::Array(items.iter().map(|i| resolve_in(i, ctx).unwrap_or(Value::Null)).collect())),
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                // Round 9 §3.3: `@@x` → `@x`. A single `@` key stays: the
                // entry check refused it in a dynamic position, and a style
                // holds `@media …` conditions.
                if let Some(r) = resolve_in(v, ctx) {
                    out.insert(k.strip_prefix('@').filter(|t| t.starts_with('@')).unwrap_or(k).to_string(), r);
                }
            }
            Some(Value::Object(out))
        }
        other => Some(other.clone()),
    }
}

/// Every binding path a prop tree reads (absolute), for dependency tracking.
pub fn binding_paths(value: &Value, scope: &str, out: &mut Vec<String>) {
    if is_binding(value) {
        out.push(absolute_path(value["@path"].as_str().unwrap_or(""), scope));
        return;
    }
    match value {
        Value::Array(items) => items.iter().for_each(|i| binding_paths(i, scope, out)),
        Value::Object(map) => map.values().for_each(|v| binding_paths(v, scope, out)),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// The bind pass (round 1, `src/dynamic.ts`)
// ---------------------------------------------------------------------------

/// A node's `visible`: absent = shown; else its resolved truthiness.
pub fn is_visible(visible: Option<&Value>, ctx: &ResolveContext) -> bool {
    match visible {
        None => true,
        // Round 9 §6.7: the 1.0 boolean coercion.
        Some(v) => coerce_boolean(resolve_value(v, ctx).as_ref()),
    }
}

/// A DATA schema: a shape-less `object` (any object) or an array of them —
/// Table `rows` in the core catalog. A literal value there is the author's
/// data, copied verbatim: no binding, call or `$string.<id>` inside it is
/// interpreted. A dynamic value AT the position still resolves (and its
/// result is never descended). `src/dynamic.ts isDataSchema`.
pub fn is_data_schema(schema: Option<&PropSchema>) -> bool {
    match schema {
        Some(s) if s.type_ == "object" => s.shape.is_none(),
        Some(s) if s.type_ == "array" => s.items.as_deref().is_some_and(|items| is_data_schema(Some(items))),
        _ => false,
    }
}

/// One prop value resolved along its schema: dynamic → resolved, DATA
/// literal → verbatim, arrays and shaped objects → per item / property,
/// anything else → [`resolve_value`] (any depth).
pub fn resolve_prop(value: &Value, schema: Option<&PropSchema>, ctx: &ResolveContext, defs: &indexmap::IndexMap<String, DefSchema>) -> Option<Value> {
    if is_dynamic(value) {
        return resolve_value(value, ctx);
    }
    if is_data_schema(schema) {
        return Some(value.clone());
    }
    if let (Some(s), Value::Array(items)) = (schema, value) {
        if s.type_ == "array" {
            if let Some(item_schema) = s.items.as_deref() {
                return Some(Value::Array(items.iter().map(|i| resolve_prop(i, Some(item_schema), ctx, defs).unwrap_or(Value::Null)).collect()));
            }
        }
    }
    let shape = schema.filter(|s| s.type_ == "object").and_then(|s| s.shape.as_ref()).and_then(|name| defs.get(name));
    if let (Some(shape), Value::Object(map)) = (shape, value) {
        let mut out = Map::new();
        for (k, v) in map {
            if let Some(r) = resolve_prop(v, shape.properties.get(k), ctx, defs) {
                out.insert(k.clone(), r);
            }
        }
        return Some(Value::Object(out));
    }
    resolve_value(value, ctx)
}

/// A node's props resolved along its component's schema (an unknown
/// component's props resolve at any depth).
pub fn resolve_node_props(def: Option<&ComponentDef>, props: &Map<String, Value>, ctx: &ResolveContext, defs: &indexmap::IndexMap<String, DefSchema>) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in props {
        if let Some(r) = resolve_prop(v, def.and_then(|d| d.props.get(k)), ctx, defs) {
            out.insert(k.clone(), r);
        }
    }
    out
}

/// The BIND pass a renderer runs over an expanded tree for one data model:
/// every prop resolved along its schema ([`resolve_node_props`]: DATA props
/// verbatim), every style value, recipe prop and `accessibility` value
/// resolved, a node whose `visible` resolves falsy dropped with its subtree,
/// `visible` itself removed. Actions stay unresolved (they evaluate at press
/// time, [`run_action`]); a `template` and the slots of a ROW-SCOPED
/// component (Table cells) stay UNBOUND — the painter binds them per item /
/// per row ([`bind_row_slot`]). Pure; `fixtures/bind-time.json` locks it.
pub fn bind_tree(node: &UiNode, ctx: &ResolveContext) -> Option<UiNode> {
    match ctx.view {
        Some(view) => bind_node(node, ctx, view),
        None => bind_node(node, ctx, &CatalogView::core()),
    }
}

fn bind_node(node: &UiNode, ctx: &ResolveContext, view: &CatalogView) -> Option<UiNode> {
    if !is_visible(node.visible.as_ref(), ctx) {
        return None;
    }
    let resolve_map = |m: &Map<String, Value>| match resolve_value(&Value::Object(m.clone()), ctx) {
        Some(Value::Object(out)) => out,
        _ => Map::new(),
    };
    let def = view.components.get(&node.component);
    let mut out = UiNode::new(node.id.clone(), node.component.clone());
    out.props = resolve_node_props(def, &node.props, ctx, &view.defs);
    out.style = node.style.as_ref().map(resolve_map);
    out.on = node.on.clone();
    out.accessibility = match node.accessibility.as_ref().map(|a| resolve_value(a, ctx)) {
        Some(Some(Value::Object(a))) if !a.is_empty() => Some(Value::Object(a)),
        _ => None,
    };
    out.children = node.children.iter().filter_map(|c| bind_node(c, ctx, view)).collect();
    if let Some(slots) = &node.slots {
        if def.is_some_and(ComponentDef::has_row_slots) {
            out.slots = Some(slots.clone());
        } else {
            let bound: indexmap::IndexMap<String, UiNode> = slots.iter().filter_map(|(k, c)| bind_node(c, ctx, view).map(|b| (k.clone(), b))).collect();
            if !bound.is_empty() {
                out.slots = Some(bound);
            }
        }
    }
    out.template = node.template.clone();
    out.recipe = node.recipe.as_ref().map(|r| crate::types::Recipe { macro_: r.macro_.clone(), part: r.part.clone(), props: resolve_map(&r.props), authored: r.authored.clone() });
    Some(out)
}

/// A row-scoped slot cell bound for row `index` (`src/dynamic.ts
/// bindRowSlot` + `rowScope`). `rows_prop` = the UNBOUND `rows` value: a
/// binding → relative paths read the row at `<its pointer>/<index>` in the
/// data model (and a `set` writes into it); a literal or a call → relative
/// paths read inside `rows[index]` (a relative `set` writes nothing).
/// `index` = the row's index in `rows` as given, before any local sort.
pub fn bind_row_slot(slot: &UiNode, rows_prop: &Value, rows: &[Value], index: usize, ctx: &ResolveContext) -> Option<UiNode> {
    if is_binding(rows_prop) {
        let base = format!("{}/{index}", absolute_path(rows_prop["@path"].as_str().unwrap_or(""), ctx.scope));
        let row_ctx = ResolveContext { scope: &base, item: None, index: Some(index), ..*ctx };
        return bind_tree(slot, &row_ctx);
    }
    let null = Value::Null;
    let row_ctx = ResolveContext { item: Some(rows.get(index).unwrap_or(&null)), index: Some(index), ..*ctx };
    bind_tree(slot, &row_ctx)
}

/// Round 2 (§4): a List's `section` header bound for section `index`
/// (`src/dynamic.ts bindSectionHeader` + `sectionScope`): relative paths
/// read the LITERAL item `{value, count, index}`, absolute ones the data.
pub fn bind_section_header(slot: &UiNode, section: &crate::list::ListSection, index: usize, ctx: &ResolveContext) -> Option<UiNode> {
    let item = serde_json::json!({"value": section.value, "count": section.count, "index": index});
    let section_ctx = ResolveContext { item: Some(&item), ..*ctx };
    bind_tree(slot, &section_ctx)
}

/// An event an action dispatches, its context resolved BEFORE any write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionEvent {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
    /// Round 9 §1.3: when `event.userMessage` resolved to a string.
    #[serde(default, rename = "userMessage", skip_serializing_if = "Option::is_none")]
    pub user_message: Option<String>,
}

/// A function other than `set` the host must run (`openUrl`…), args resolved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionCall {
    pub call: String,
    pub args: Map<String, Value>,
    /// Round 9 §5.5: the call's own catalog.
    #[serde(default, rename = "catalogId", skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
}

/// What a press does (`src/dynamic.ts ActionOutcome`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionOutcome {
    /// The data model after the action's `set` (unchanged without one).
    pub data: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<ActionEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<ActionCall>,
    /// The absolute pointer `set` wrote (not part of the TS outcome; the
    /// surface reports it as `DataChanged`).
    #[serde(skip)]
    pub written: Option<(String, Value)>,
    /// VAPP-103: the `set` was refused ([`set_pointer`]'s reason).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Round 9 §6.8: resolving failed: the action stopped (no write, no event).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// An action's event and its `functionCall` (the call, its args), resolved.
fn resolve_action<'a>(action: &'a Value, opts: &ResolveContext) -> (Option<ActionEvent>, Option<(&'a Value, Map<String, Value>)>) {
    let event = action.get("event").filter(|e| e.is_object()).map(|e| ActionEvent {
        name: e.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        context: e.get("context").filter(|c| !c.is_null()).map(|c| resolve_in(c, opts).unwrap_or(Value::Null)),
        user_message: e.get("userMessage").and_then(|m| resolve_in(m, opts)).and_then(|m| m.as_str().map(str::to_string)),
    });
    // A2UI's `functionCall`.
    let function = action.get("functionCall").filter(|f| f.is_object()).map(|function| {
        let args = match resolve_in(function.get("args").unwrap_or(&Value::Object(Map::new())), opts) {
            Some(Value::Object(a)) => a,
            _ => Map::new(),
        };
        (function, args)
    });
    (event, function)
}

/// What [`run_action`] would do now, as a value to compare: it changes when
/// the action or one of its resolved arguments does (micro-display.md: a tap
/// on an older action is stale). Nothing runs and no host route is asked, so
/// it is safe on every frame: an argument only the route can answer counts by
/// the data it reads. The clock is pinned: `now()` as an argument is the same
/// action from one frame to the next.
pub fn action_identity(action: &Value, ctx: &ResolveContext) -> Value {
    let reads = std::cell::RefCell::new(Vec::new());
    let opts = ResolveContext { position: Position::Action, on_error: None, route: None, now: Some(0.0), reads: Some(&reads), ..*ctx };
    let scope = FailureScope::new();
    let (event, function) = scope.run(|| resolve_action(action, &opts));
    let failed = scope.take().is_some();
    let read: Vec<Value> = if failed { reads.borrow().iter().map(|p| get_pointer(ctx.data, p).cloned().unwrap_or(Value::Null)).collect() } else { vec![] };
    serde_json::json!({"action": action, "scope": ctx.scope, "event": event, "args": function.map(|(_, args)| args), "read": read})
}

/// What a press does: resolve the function args and the event context
/// against the data AS IT IS, then apply `set` (relative paths against the
/// scope, missing objects created), then hand back the event.
pub fn run_action(action: &Value, ctx: &ResolveContext) -> ActionOutcome {
    let mut out = ActionOutcome { data: ctx.data.clone(), event: None, call: None, written: None, error: None, failure: None };
    let opts = ResolveContext { position: Position::Action, on_error: None, ..*ctx };
    let scope = FailureScope::new();
    let (event, function) = scope.run(|| resolve_action(action, &opts));
    if let Some(failure) = scope.take() {
        out.failure = Some(failure);
        return out;
    }
    if let Some((function, args)) = function {
        let name = function.get("@call").and_then(Value::as_str).unwrap_or("").to_string();
        match (name.as_str(), args.get("path").and_then(Value::as_str)) {
            // A relative path under a literal-item scope names no data: no write.
            ("set", Some(path)) if !path.starts_with('/') && ctx.item.is_some() => {}
            ("set", None) => {}
            ("set", Some(path)) => {
                let pointer = absolute_path(path, ctx.scope);
                let value = args.get("value").cloned();
                // No value: the key exists without one, which JSON drops
                // (the containers on the way are still created).
                let written = set_pointer(&mut out.data, &pointer, Some(value.clone().unwrap_or(Value::Null))).and_then(|()| match value {
                    None => set_pointer(&mut out.data, &pointer, None),
                    Some(_) => Ok(()),
                });
                match written {
                    Ok(()) => out.written = Some((pointer, value.unwrap_or(Value::Null))),
                    Err(e) => out.error = Some(e),
                }
            }
            _ => out.call = Some(ActionCall { call: name, args, catalog_id: function.get("catalogId").and_then(Value::as_str).map(str::to_string) }),
        }
    }
    out.event = event;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pointers_get_and_set() {
        let mut data = json!({"user": {"name": "Ada"}, "items": [1, 2]});
        assert_eq!(get_pointer(&data, "/user/name"), Some(&json!("Ada")));
        assert_eq!(get_pointer(&data, "/items/1"), Some(&json!(2)));
        set_pointer(&mut data, "/user/age", Some(json!(36))).unwrap();
        set_pointer(&mut data, "/items/-", Some(json!(3))).unwrap();
        set_pointer(&mut data, "/items/0", None).unwrap();
        assert_eq!(data, json!({"user": {"name": "Ada", "age": 36}, "items": [2, 3]}));
        set_pointer(&mut data, "/new/deep/key", Some(json!(true))).unwrap();
        assert_eq!(get_pointer(&data, "/new/deep/key"), Some(&json!(true)));
        assert_eq!(absolute_path("name", "/items/3"), "/items/3/name");
        assert_eq!(absolute_path("", "/items/3"), "/items/3");
        assert_eq!(absolute_path("/x", "/items/3"), "/x");
        assert_eq!(absolute_path("x", ""), "/x");
        assert_eq!(absolute_path("", ""), "");
        let mut fresh = json!({});
        set_pointer(&mut fresh, "/a/0/b", Some(json!(1))).unwrap();
        assert_eq!(fresh, json!({"a": {"0": {"b": 1}}}), "missing containers are objects (writePointer)");
    }

    #[test]
    fn functions_resolve() {
        let data = json!({"n": 3, "email": "a@b.co", "price": 1234.5});
        let ctx = ResolveContext::new(&data, "");
        let call = |name: &str, args: Value| resolve_value(&json!({"@call": name, "args": args}), &ctx);
        assert_eq!(call("required", json!({"value": {"@path": "/email"}})), Some(json!({"valid": true})));
        assert_eq!(call("email", json!({"value": {"@path": "/email"}})), Some(json!({"valid": true})));
        assert_eq!(call("regex", json!({"value": "ab12", "pattern": "^[a-z]+\\d{2}$"})), Some(json!({"valid": true})));
        assert_eq!(call("regex", json!({"value": "ab1", "pattern": "^[a-z]+\\d{2}$"})), Some(json!({"valid": false})));
        assert_eq!(call("formatNumber", json!({"value": {"@path": "/price"}})), Some(json!("1,234.5")));
        assert_eq!(call("formatPercent", json!({"value": 0.256})), Some(json!("26%")));
        assert_eq!(call("formatNumber", json!({"value": 1234.5, "decimals": 2})), Some(json!("1,234.50")));
        assert_eq!(call("formatCurrency", json!({"value": 1234.5, "currency": "USD"})), Some(json!("$1,234.50")));
        assert_eq!(call("formatString", json!({"value": "n = ${/n}"})), Some(json!("n = 3")));
        assert_eq!(call("pluralize", json!({"value": {"@path": "/n"}, "one": "item", "other": "items"})), Some(json!("items")));
        assert_eq!(call("pluralize", json!({"value": 1, "other": "items"})), Some(json!("items")));
        assert_eq!(call("pluralize", json!({"value": "x"})), None);
        assert_eq!(call("formatDate", json!({"value": "2026-10-07", "format": "d MMM yyyy"})), Some(json!("7 Oct 2026")));
        assert_eq!(call("formatDate", json!({"value": "2026-10-07", "format": "EEE"})), Some(json!("Wed")));
        assert_eq!(call("and", json!({"values": [true, 1]})), Some(json!(true)));
        assert_eq!(call("not", json!({"value": ""})), Some(json!(true)));
        assert_eq!(call("length", json!({"value": "abc", "min": 2, "max": 3})), Some(json!({"valid": true})));
        assert_eq!(call("numeric", json!({"value": "12", "min": 10})), Some(json!({"valid": true})));
        assert_eq!(call("numeric", json!({"value": " "})), Some(json!({"valid": false})));
        assert_eq!(call("email", json!({"value": "a@..b"})), Some(json!({"valid": true})));
        assert_eq!(call("email", json!({"value": "a@b."})), Some(json!({"valid": false})));
    }

    #[test]
    fn a_section_header_binds_its_section() {
        let header: UiNode = serde_json::from_value(json!({"id": "h", "component": "Text", "props": {"text": {"@call": "concat", "args": {"values": [{"@path": "value"}, " · ", {"@path": "count"}, " · ", {"@path": "/title"}]}}}})).unwrap();
        let data = json!({"title": "Inbox"});
        let section = crate::list::ListSection { value: "Today".into(), start: 0, count: 2 };
        let bound = bind_section_header(&header, &section, 0, &ResolveContext::new(&data, "")).unwrap();
        assert_eq!(bound.props["text"], json!("Today · 2 · Inbox"));
    }

    #[test]
    fn a_bound_submenu_resolves_to_the_rows_of_its_source() {
        // Round 3: `menuItem.items` is bindable; a submenu's rows may come
        // from a host source (`bindDataModel` → statuses, members, labels).
        let view = CatalogView::core();
        let def = view.components.get("Menu").expect("Menu");
        let props = json!({"items": [
            {"label": "Rename", "value": "rename"},
            {"kind": "submenu", "label": "Status", "items": {"@path": "/statuses"}},
        ]});
        let props = props.as_object().unwrap();
        assert_eq!(crate::validate::validate_props(def, props, "props", &view), vec![]);
        let data = json!({"statuses": [{"label": "Backlog", "value": "backlog"}, {"label": "Done", "value": "done", "icon": "ui-check"}]});
        let out = resolve_node_props(Some(def), props, &ResolveContext::new(&data, ""), &view.defs);
        assert_eq!(out["items"][0], json!({"label": "Rename", "value": "rename"}));
        assert_eq!(out["items"][1]["items"], data["statuses"]);
        // An unset source resolves to nothing: the submenu has no rows.
        let empty = resolve_node_props(Some(def), props, &ResolveContext::new(&json!({}), ""), &view.defs);
        assert!(empty["items"][1].get("items").is_none());
    }

    #[test]
    fn a_menu_binds_its_rows_and_their_checked_state() {
        // #EDE-252: `Menu.items` is bindable: a menu's rows from a host
        // source (a tray item's dbusmenu), a checkbox row's state per row.
        let view = CatalogView::core();
        let def = view.components.get("Menu").expect("Menu");
        let bound = json!({"items": {"@path": "menu"}, "openOn": "contextmenu"});
        assert_eq!(crate::validate::validate_props(def, bound.as_object().unwrap(), "props", &view), vec![]);
        let data = json!({"menu": [{"label": "Quit", "value": "3", "icon": "ui-close"}]});
        let out = resolve_node_props(Some(def), bound.as_object().unwrap(), &ResolveContext::new(&data, ""), &view.defs);
        assert_eq!(out["items"], data["menu"]);
        let literal = json!({"items": [{"kind": "checkbox", "label": "Pinned", "value": "pin", "checked": {"@path": "pinned"}}]});
        assert_eq!(crate::validate::validate_props(def, literal.as_object().unwrap(), "props", &view), vec![]);
        let out = resolve_node_props(Some(def), literal.as_object().unwrap(), &ResolveContext::new(&json!({"pinned": true}), ""), &view.defs);
        assert_eq!(out["items"][0]["checked"], json!(true));
    }

    #[test]
    fn template_scope_resolves_relative_paths() {
        let data = json!({"items": [{"name": "one"}, {"name": "two"}]});
        let ctx = ResolveContext::new(&data, "/items/1");
        assert_eq!(resolve_value(&json!({"@path": "name"}), &ctx), Some(json!("two")));
        let mut paths = Vec::new();
        binding_paths(&json!({"a": {"@path": "name"}, "b": [{"@path": "/x"}]}), "/items/1", &mut paths);
        assert_eq!(paths, vec!["/items/1/name", "/x"]);
    }
}
