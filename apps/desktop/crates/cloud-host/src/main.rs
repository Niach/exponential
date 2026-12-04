//! `exponential-cloud-host run --config <path>` (the systemd unit) and
//! `exponential-cloud-host public-key --config <path>` (for registering the
//! box: prints the host key, creating it on first use).

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{bail, Result};
use cloud_host::config::HostConfig;
use cloud_host::platform::SystemPlatform;
use cloud_host::protocol::HostKey;
use cloud_host::vm::Host;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = args
        .windows(2)
        .find(|w| w[0] == "--config")
        .map(|w| PathBuf::from(&w[1]))
        .unwrap_or_else(|| PathBuf::from("/etc/exponential-cloud-host/config.json"));
    let cfg = HostConfig::load(&config)?;
    match args.first().map(String::as_str) {
        Some("public-key") => {
            println!("{}", HostKey::load_or_create(&cfg.key_path)?.public_hex());
            Ok(())
        }
        Some("run") => {
            let key = Arc::new(HostKey::load_or_create(&cfg.key_path)?);
            let host = Arc::new(Host::open(cfg, Arc::new(SystemPlatform))?);
            host.setup_host()?;
            // The miner watchdog + egress cap run on the host's own clock,
            // whether or not the server is connected (#EXP-2367).
            let watched = host.clone();
            std::thread::Builder::new().name("watchdog".into()).spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(watched.cfg.watchdog.sample_secs.max(1)));
                watched.watch_all();
            })?;
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(cloud_host::client::run(host, key))
        }
        _ => bail!("usage: exponential-cloud-host <run|public-key> [--config <path>]"),
    }
}
