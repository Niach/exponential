//! #EDE-322: what an AT-SPI client of the person's user sees of a sealed
//! prompt, on a session bus and an accessibility bus of the test's own
//! (`tests/atspi_probe.py`).

use std::{
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A session bus and an accessibility bus of the test's own, the
/// accessibility tree switched on (`org.a11y.Status.IsEnabled`): what a
/// screen reader turns on. Never the person's buses or settings
/// (`GSETTINGS_BACKEND=memory`).
pub struct A11y {
    _bus: Kill,
    _launcher: Kill,
    pub address: String,
}

/// A probe running in the background ([`A11y::listen`]).
pub struct Listening(Child);

impl Listening {
    /// What it heard, once it ends.
    pub fn heard(self) -> serde_json::Value {
        let out = self.0.wait_with_output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("the probe: {e}: {} {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }
}

impl A11y {
    pub fn start(dir: &Path) -> Option<A11y> {
        let launcher = ["/usr/libexec/at-spi-bus-launcher", "/usr/lib/at-spi2-core/at-spi-bus-launcher"].into_iter().find(|p| Path::new(p).exists())?;
        if Command::new("python3").args(["-I", "-c", "import gi; gi.require_version('Atspi', '2.0')"]).status().ok()?.code() != Some(0) {
            return None;
        }
        let config = dir.join("session.conf");
        std::fs::write(&config, format!("<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n<busconfig><type>session</type><listen>unix:dir={}</listen><policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n", dir.display())).unwrap();
        let mut bus = Command::new("dbus-daemon").arg(format!("--config-file={}", config.display())).args(["--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().ok()?;
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(bus.stdout.take().unwrap()), &mut address).ok()?;
        let address = address.trim().to_string();
        let bus = Kill(bus);
        let launcher = Kill(Command::new(launcher).arg("--launch-immediately").env("DBUS_SESSION_BUS_ADDRESS", &address).env("GSETTINGS_BACKEND", "memory").stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?);
        let set = || Command::new("dbus-send").args([&format!("--bus={address}"), "--print-reply", "--dest=org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties.Set", "string:org.a11y.Status", "string:IsEnabled", "variant:boolean:true"]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !set() {
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Some(A11y { _bus: bus, _launcher: launcher, address })
    }

    fn command(&self, args: &[&str]) -> Command {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/atspi_probe.py");
        let mut command = Command::new("python3");
        command.arg("-I").arg(&script).arg("exponential-sealed").args(args).env("DBUS_SESSION_BUS_ADDRESS", &self.address).env("GSETTINGS_BACKEND", "memory");
        command
    }

    /// `tests/atspi_probe.py` against the app `exponential-sealed`.
    pub fn probe(&self, args: &[&str]) -> serde_json::Value {
        let out = self.command(args).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("the probe: {e}: {} {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    /// Every event the app's tree sends for `seconds`, in the background.
    /// Ready when this returns (the probe has found the app and listens).
    pub fn listen(&self, seconds: u32) -> Listening {
        let mut child = self.command(&["listen", &seconds.to_string()]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stderr.as_mut().unwrap()), &mut line).unwrap();
        assert_eq!(line.trim(), "listening", "the probe did not start listening");
        Listening(child)
    }
}

/// The nodes named `name` in a probe's answer.
pub fn nodes<'a>(probe: &'a serde_json::Value, name: &str) -> Vec<&'a serde_json::Value> {
    probe["nodes"].as_array().map(|n| n.iter().filter(|n| n["name"] == name).collect()).unwrap_or_default()
}

/// The nodes of role `role` in a probe's answer.
pub fn with_role<'a>(probe: &'a serde_json::Value, role: &str) -> Vec<&'a serde_json::Value> {
    probe["nodes"].as_array().map(|n| n.iter().filter(|n| n["role"] == role).collect()).unwrap_or_default()
}

pub fn focused(node: &serde_json::Value) -> bool {
    node["states"].as_array().is_some_and(|s| s.iter().any(|s| s == "focused"))
}
