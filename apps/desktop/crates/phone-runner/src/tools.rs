//! Modules as local tools. A run reaches tools ONLY through its
//! [`HubGrant`] (eagent's rule): on a desktop that is the eMCP hub over
//! loopback; on a phone nothing listens, so the grant names the in-process
//! [`LocalHub`] and its servers, and the [`ToolHub`] answers in process with
//! the same rules (a server the grant does not name is invisible, a `write`
//! tool needs a `write` grant, names are `<server>__<tool>`). A later backend
//! that hands the phone a real hub endpoint plugs in another [`ToolHub`].

use std::sync::{Arc, RwLock};

use eagent::provider::{hub_server_name_valid, HubGrant, HubLevel};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The hub's separator between a server and its tool.
pub const SEPARATOR: &str = "__";

/// One tool as a model sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// The module (hub server) it belongs to: `tasks`, `clock`, ….
    pub server: String,
    pub name: String,
    pub description: String,
    /// JSON Schema of its arguments (an `object`).
    pub parameters: Value,
    /// It changes something (needs a `write` grant).
    #[serde(default)]
    pub write: bool,
}

impl ToolSpec {
    /// `<server>__<tool>`, the name the model calls it by.
    pub fn full_name(&self) -> String {
        format!("{}{SEPARATOR}{}", self.server, self.name)
    }

    fn allowed(&self, grant: &HubGrant) -> bool {
        let level = grant.level(&self.server);
        if self.write {
            level == HubLevel::Write
        } else {
            level >= HubLevel::Read
        }
    }
}

/// A module's tool, answered in process.
pub trait LocalTool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    /// Run it; `Ok` = the result the model reads, `Err` = why it failed
    /// (the model reads that too).
    fn call(&self, arguments: &Map<String, Value>) -> Result<String, String>;
}

/// Where a run's tools are listed and called, under its grant.
pub trait ToolHub: Send + Sync {
    fn list(&self, grant: &HubGrant) -> Vec<ToolSpec>;
    fn call(&self, grant: &HubGrant, name: &str, arguments: &Map<String, Value>) -> Result<String, String>;
}

/// The in-process hub: the modules registered on this phone.
#[derive(Default)]
pub struct LocalHub {
    tools: RwLock<Vec<Arc<dyn LocalTool>>>,
}

impl LocalHub {
    pub fn new() -> LocalHub {
        LocalHub::default()
    }

    /// Add a tool; one with the same full name is replaced. A server name
    /// the hub would refuse is an error.
    pub fn add(&self, tool: Arc<dyn LocalTool>) -> Result<(), String> {
        let spec = tool.spec();
        if !hub_server_name_valid(&spec.server) {
            return Err(format!("`{}` is not a hub server name", spec.server));
        }
        if spec.name.is_empty() || spec.name.contains(SEPARATOR) {
            return Err(format!("`{}` is not a tool name", spec.name));
        }
        let mut tools = self.tools.write().unwrap();
        let name = spec.full_name();
        tools.retain(|known| known.spec().full_name() != name);
        tools.push(tool);
        Ok(())
    }

    /// Remove every tool of `server` (a module switched off).
    pub fn remove_server(&self, server: &str) {
        self.tools.write().unwrap().retain(|tool| tool.spec().server != server);
    }

    /// The servers with at least one tool, sorted.
    pub fn servers(&self) -> Vec<String> {
        let mut servers: Vec<String> = self
            .tools
            .read()
            .unwrap()
            .iter()
            .map(|tool| tool.spec().server)
            .collect();
        servers.sort();
        servers.dedup();
        servers
    }
}

impl ToolHub for LocalHub {
    fn list(&self, grant: &HubGrant) -> Vec<ToolSpec> {
        self.tools
            .read()
            .unwrap()
            .iter()
            .map(|tool| tool.spec())
            .filter(|spec| spec.allowed(grant))
            .collect()
    }

    fn call(&self, grant: &HubGrant, name: &str, arguments: &Map<String, Value>) -> Result<String, String> {
        let tool = self
            .tools
            .read()
            .unwrap()
            .iter()
            .find(|tool| tool.spec().full_name() == name)
            .cloned();
        match tool {
            Some(tool) if tool.spec().allowed(grant) => tool.call(arguments),
            // Not granted reads exactly like not there: the run can't probe.
            _ => Err(format!("no tool `{name}`")),
        }
    }
}

/// The built-in `clock` module: the phone's local time, so even a fresh
/// install has one tool to call.
pub struct Clock;

impl LocalTool for Clock {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            server: "clock".to_string(),
            name: "now".to_string(),
            description: "The current local date, time and weekday on this phone.".to_string(),
            parameters: serde_json::json!({ "type": "object", "properties": {} }),
            write: false,
        }
    }

    fn call(&self, _arguments: &Map<String, Value>) -> Result<String, String> {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|err| err.to_string())?
            .as_secs();
        let offset = local_offset(secs);
        let local = secs.saturating_add_signed(offset);
        let weekday = [
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
        ][(local / 86_400 % 7) as usize];
        Ok(format!("{} ({weekday})", rfc3339(local, offset)))
    }
}

/// The phone's UTC offset (seconds) at `secs`, from its time zone.
#[cfg(unix)]
fn local_offset(secs: u64) -> i64 {
    let time = secs as libc::time_t;
    // SAFETY: localtime_r only writes the `tm` we hand it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        0
    } else {
        tm.tm_gmtoff as i64
    }
}

#[cfg(not(unix))]
fn local_offset(_secs: u64) -> i64 {
    0
}

/// UTC `secs` since the epoch as RFC 3339 (`…Z`).
pub fn utc_rfc3339(secs: u64) -> String {
    rfc3339(secs, 0)
}

/// Local `secs` (already shifted by `offset`) as RFC 3339 with that offset
/// (civil-from-days).
fn rfc3339(secs: u64, offset: i64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let zone = if offset == 0 {
        "Z".to_string()
    } else {
        let sign = if offset < 0 { '-' } else { '+' };
        format!("{sign}{:02}:{:02}", offset.abs() / 3600, offset.abs() % 3600 / 60)
    };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}{zone}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo {
        server: &'static str,
        write: bool,
    }

    impl LocalTool for Echo {
        fn spec(&self) -> ToolSpec {
            ToolSpec {
                server: self.server.to_string(),
                name: "echo".to_string(),
                description: "Echo.".to_string(),
                parameters: serde_json::json!({ "type": "object" }),
                write: self.write,
            }
        }

        fn call(&self, arguments: &Map<String, Value>) -> Result<String, String> {
            Ok(Value::Object(arguments.clone()).to_string())
        }
    }

    fn grant(levels: &[(&str, HubLevel)]) -> HubGrant {
        let token = eagent::provider::Token::new("0".repeat(64)).unwrap();
        levels.iter().fold(
            HubGrant::new("http://127.0.0.1/local-hub", token),
            |grant, (server, level)| grant.server(*server, *level),
        )
    }

    #[test]
    fn the_grant_decides_what_a_run_sees_and_calls() {
        let hub = LocalHub::new();
        hub.add(Arc::new(Echo {
            server: "tasks",
            write: true,
        }))
        .unwrap();
        hub.add(Arc::new(Echo {
            server: "notes",
            write: false,
        }))
        .unwrap();
        let read = grant(&[("tasks", HubLevel::Read), ("notes", HubLevel::Read)]);
        let names: Vec<String> = hub.list(&read).iter().map(ToolSpec::full_name).collect();
        assert_eq!(names, ["notes__echo"]);
        assert!(
            hub.call(&read, "tasks__echo", &Map::new()).is_err(),
            "write tool under a read grant"
        );
        let write = grant(&[("tasks", HubLevel::Write)]);
        assert_eq!(hub.call(&write, "tasks__echo", &Map::new()).unwrap(), "{}");
        assert!(
            hub.call(&write, "notes__echo", &Map::new()).is_err(),
            "server not granted"
        );
        assert_eq!(hub.servers(), ["notes", "tasks"]);
        hub.remove_server("tasks");
        assert_eq!(hub.servers(), ["notes"]);
    }

    #[test]
    fn bad_names_are_refused() {
        let hub = LocalHub::new();
        assert!(hub
            .add(Arc::new(Echo {
                server: "Tasks",
                write: false
            }))
            .is_err());
        assert!(hub
            .add(Arc::new(Echo {
                server: "a__b",
                write: false
            }))
            .is_err());
    }

    #[test]
    fn utc_dates_are_civil() {
        assert_eq!(utc_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_rfc3339(1_797_163_199), "2026-12-13T11:59:59Z");
        assert_eq!(rfc3339(1_797_163_199 + 3600, 3600), "2026-12-13T12:59:59+01:00");
        assert_eq!(rfc3339(1_797_163_199 - 16_200, -16_200), "2026-12-13T07:29:59-04:30");
        let now = Clock.call(&Map::new()).unwrap();
        assert!(now.ends_with("day)"), "{now}");
    }
}
