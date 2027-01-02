//! The MCP face's tool list (`arcos-services tools`): every domain's
//! actions, each with the capability its description names. A new action
//! is added here on purpose, so the list the agents see never drifts.

use ede_services::{mcp::tools, Registry};

#[test]
fn every_domain_lists_its_tools_with_their_capability() {
    let registry = Registry::default();
    let tools = tools(&registry);
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let expected = [
        "network_get", "network_wifi_enable", "network_connect", "network_disconnect", "network_wired_enable", "network_vpn_connect", "network_vpn_disconnect",
        "sound_get", "sound_set_volume", "sound_mute", "sound_set_mic_volume", "sound_mute_mic", "sound_set_default", "sound_set_default_source", "sound_set_stream_volume", "sound_mute_stream",
        "media_get", "media_play_pause", "media_next", "media_previous", "media_stop", "media_seek",
        "bluetooth_get", "bluetooth_power", "bluetooth_connect", "bluetooth_disconnect", "bluetooth_discover",
        "power_get", "power_set_profile", "power_suspend", "power_hibernate", "power_reboot", "power_poweroff",
        "disks_get", "disks_mount", "disks_unmount", "disks_eject",
        "updates_get", "updates_refresh", "updates_upgrade",
        "firmware_get", "firmware_refresh",
        "printers_get", "printers_cancel", "printers_cancel_all",
        "about_get", "about_check",
    ];
    assert_eq!(names, expected);
    let cap = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap()["description"].as_str().unwrap().rsplit("Needs the ").next().unwrap().to_string();
    for ui in ["sound_set_stream_volume", "sound_mute_stream", "sound_set_default_source", "media_play_pause", "media_seek"] {
        assert!(cap(ui).starts_with("ui capability"), "{ui}: {}", cap(ui));
    }
    for system in ["network_wired_enable", "network_vpn_connect", "network_vpn_disconnect", "network_wifi_enable"] {
        assert!(cap(system).starts_with("system capability"), "{system}: {}", cap(system));
    }
    let seek = tools.iter().find(|t| t["name"] == "media_seek").unwrap();
    assert_eq!(seek["inputSchema"]["required"], serde_json::json!(["position"]));
}

/// #EDE-316: the `secrets` domain is never an MCP tool, not even in the
/// daemon's own registry where it exists, and a tool name spelled like one
/// finds nothing. Fails the moment a secrets action shows up on the face.
#[test]
fn secrets_never_reach_the_mcp_face() {
    let registry = Registry::new(ede_services::domains::served());
    assert!(registry.names().contains(&"secrets"), "the daemon serves it to the shell");
    let tools = tools(&registry);
    for t in &tools {
        let name = t["name"].as_str().unwrap();
        assert!(!name.starts_with("secrets"), "{name} is on the MCP face");
        assert!(!t.to_string().contains("KeePass"), "{name} mentions the secret manager");
    }
    assert_eq!(tools.len(), tools_of_default().len(), "served() adds nothing to the face");
    for name in ["secrets_get", "secrets_set_keeper", "secrets_merge", "secrets_revoke", "secrets_request_change"] {
        assert_eq!(ede_services::mcp::split_tool(&registry, name), None, "{name}");
    }
    assert!(registry.call("secrets", "set_keeper", &serde_json::json!({"enabled": true}), &ede_protocol::Capability::ALL).is_err(), "and no non-person call reaches it");
}

/// #AOS-5: the person's mail is no tool either, and nobody else's call
/// reaches it.
#[test]
fn mail_never_reaches_the_mcp_face() {
    let registry = Registry::new(ede_services::domains::served());
    assert!(registry.names().contains(&"mail") && !registry.names_for(false).contains(&"mail"));
    assert!(tools(&registry).iter().all(|t| !t["name"].as_str().unwrap().starts_with("mail")));
    assert_eq!(ede_services::mcp::split_tool(&registry, "mail_open"), None);
    assert!(registry.call("mail", "check", &serde_json::json!({}), &ede_protocol::Capability::ALL).is_err());
    assert!(registry.snapshot_as("mail", false).is_err());
}

fn tools_of_default() -> Vec<serde_json::Value> {
    tools(&Registry::default())
}
