//! What an app shows on a small screen: its **face**, a JSON file next to
//! the computer's data, never in the app host's code (an app's definition
//! can be private to its team). One kind for now: today's hours.
//!
//! ```json
//! {
//!   "app": "exponential-time-tracker",
//!   "title": "Time tracker",
//!   "rows": {"entries": "Entry", "settings": "Settings"},
//!   "let": [["todays", "entries.filter(r, r.date == today)"]],
//!   "recorded": "sumOf(todays.map(r, r.hours))",
//!   "remaining": "160 - recorded",
//!   "save": {"action": "log", "args": {"date": "today", "hours": "hours"}}
//! }
//! ```
//!
//! - `app`: the package id (`express.id`) the face is for.
//! - `rows`: a variable per record kind, the list of its rows (`{id,
//!   createdAt, authorId, …data}`), all of them the user can read.
//! - `let`: more variables, in order, each an expression of the app's own
//!   language (eui-core's CEL) over those before.
//! - `recorded`: today's hours as stored; `remaining`: what is left, with
//!   `hours` = the hours on the screen (unsaved too) and `recorded`.
//! - `save`: the action that stores `hours` for today and its params, each
//!   an expression; a `null` one is left out.
//!
//! Every expression also sees `me` (the user's id), `today` (`YYYY-MM-DD`,
//! the computer's date) and `month` (`YYYY-MM`).

use std::collections::BTreeMap;
use std::path::Path;

use eui_core::cel::{evaluate_expression, ExpressionEnv};
use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Face {
    pub app: String,
    pub title: String,
    /// One line on what it does (the phone's app page).
    #[serde(default)]
    pub about: Option<String>,
    pub rows: BTreeMap<String, String>,
    #[serde(default, rename = "let")]
    pub lets: Vec<(String, String)>,
    pub recorded: String,
    pub remaining: String,
    pub save: Save,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Save {
    pub action: String,
    pub args: BTreeMap<String, String>,
}

/// What the face reads from.
pub struct Inputs<'a> {
    /// The app's rows as `records_list` gives them: `{id, kind, data,
    /// createdAt?, authorId?}`.
    pub rows: &'a [Value],
    pub me: &'a str,
    /// `YYYY-MM-DD`.
    pub today: &'a str,
    pub now_ms: f64,
}

/// What the screen shows, in hours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figures {
    pub recorded: f64,
    /// At the hours on the screen.
    pub remaining: f64,
}

impl Face {
    pub fn parse(text: &str) -> Result<Face, String> {
        let face: Face = serde_json::from_str(text).map_err(|e| format!("face: {e}"))?;
        if face.rows.is_empty() {
            return Err("face: no rows".into());
        }
        Ok(face)
    }

    pub fn load(path: &Path) -> Result<Face, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Face::parse(&text)
    }

    /// The faces in `dir` (`*.json`), by app; one that doesn't read is
    /// skipped and logged without its content.
    pub fn all_in(dir: &Path) -> BTreeMap<String, Face> {
        let mut faces = BTreeMap::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json") {
                match Face::load(&path) {
                    Ok(face) => {
                        faces.insert(face.app.clone(), face);
                    }
                    Err(_) => log::warn!("apps: the face {} doesn't read", path.display()),
                }
            }
        }
        faces
    }

    /// The record kinds it reads.
    pub fn kinds(&self) -> Vec<String> {
        let mut kinds: Vec<String> = self.rows.values().cloned().collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }

    fn vars(&self, i: &Inputs) -> Result<Map<String, Value>, String> {
        let mut vars = Map::new();
        vars.insert("me".into(), i.me.into());
        vars.insert("today".into(), i.today.into());
        vars.insert("month".into(), i.today.get(..7).unwrap_or_default().into());
        for (name, kind) in &self.rows {
            let list: Vec<Value> = i.rows.iter().filter(|r| r["kind"] == kind.as_str()).map(row).collect();
            vars.insert(name.clone(), Value::Array(list));
        }
        let env = env(i);
        for (name, expr) in &self.lets {
            let v = evaluate_expression(expr, &vars, &env).map_err(|e| format!("face `{name}`: {e}"))?;
            vars.insert(name.clone(), v);
        }
        Ok(vars)
    }

    /// Today's hours as stored.
    pub fn recorded(&self, i: &Inputs) -> Result<f64, String> {
        let vars = self.vars(i)?;
        number(&evaluate_expression(&self.recorded, &vars, &env(i)).map_err(|e| format!("face `recorded`: {e}"))?)
            .ok_or_else(|| "face `recorded`: not a number".into())
    }

    /// What it shows at `hours` on the screen.
    pub fn figures(&self, i: &Inputs, hours: Option<f64>) -> Result<Figures, String> {
        let mut vars = self.vars(i)?;
        let env = env(i);
        let recorded = number(&evaluate_expression(&self.recorded, &vars, &env).map_err(|e| format!("face `recorded`: {e}"))?)
            .ok_or("face `recorded`: not a number")?;
        vars.insert("recorded".into(), json_number(recorded));
        vars.insert("hours".into(), json_number(hours.unwrap_or(recorded)));
        let remaining = number(&evaluate_expression(&self.remaining, &vars, &env).map_err(|e| format!("face `remaining`: {e}"))?)
            .ok_or("face `remaining`: not a number")?;
        Ok(Figures { recorded, remaining })
    }

    /// The save action's params for `hours` today.
    pub fn save_args(&self, i: &Inputs, hours: f64) -> Result<Value, String> {
        let mut vars = self.vars(i)?;
        let env = env(i);
        let recorded = evaluate_expression(&self.recorded, &vars, &env).map_err(|e| format!("face `recorded`: {e}"))?;
        vars.insert("recorded".into(), recorded);
        vars.insert("hours".into(), json_number(hours));
        let mut args = Map::new();
        for (name, expr) in &self.save.args {
            let v = evaluate_expression(expr, &vars, &env).map_err(|e| format!("face `save.{name}`: {e}"))?;
            if !v.is_null() {
                args.insert(name.clone(), v);
            }
        }
        Ok(Value::Object(args))
    }
}

fn env<'a>(i: &Inputs) -> ExpressionEnv<'a> {
    ExpressionEnv {
        now: Some(i.now_ms),
        offset: None,
        max_steps: None,
    }
}

/// A row as the face sees it: its data with `id`, `createdAt`, `authorId`.
fn row(r: &Value) -> Value {
    let mut m = r["data"].as_object().cloned().unwrap_or_default();
    for k in ["id", "createdAt", "authorId"] {
        if let Some(v) = r.get(k).filter(|v| !v.is_null()) {
            m.insert(k.into(), v.clone());
        }
    }
    // A decimal is stored as text: the face computes with numbers.
    for (k, v) in m.iter_mut() {
        if k == "id" {
            continue;
        }
        if let Some(n) = v.as_str().filter(|s| looks_decimal(s)).and_then(|s| s.parse::<f64>().ok()) {
            *v = json_number(n);
        }
    }
    Value::Object(m)
}

/// `7.5`, `-1`, `8`: digits with at most one point, nothing else.
fn looks_decimal(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    let mut parts = digits.split('.');
    let whole = parts.next().unwrap_or_default();
    let frac = parts.next();
    parts.next().is_none()
        && !whole.is_empty()
        && whole.chars().all(|c| c.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

pub(crate) fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}
