//! Per-VM networking: a netns with the guest's tap, a veth to the host, NAT
//! twice, and the egress policy in nftables (the plan's security page):
//! no inbound; RFC1918, CGNAT, link-local/metadata, loopback, multicast,
//! other VMs and the host itself dropped; SMTP ports 25/465/587 dropped;
//! DNS and DoT only to our resolver; IPv6 dropped. Bytes the guest sends out
//! are counted (`egress`) for metering; Firecracker's rate limiter caps speed.
//! Anti-spoofing (#EXP-2367): the tap's ingress takes only frames from the
//! guest's own MAC with its own IPv4 (ARP included), so a guest can neither
//! pose as another address nor smuggle a frame past the egress policy.

use crate::config::Network;
use crate::guest_contract::{GATEWAY_IP, GUEST_IP, GUEST_MAC};
use crate::platform::Cmd;

pub const TAP: &str = "tap0";
pub const NS_VETH: &str = "eg0";
pub const VM_TABLE: &str = "exp_vm";
pub const TAP_TABLE: &str = "exp_vm_tap";
pub const HOST_TABLE: &str = "exp_cloud_host";
pub const HOST_VETH_PREFIX: &str = "expv";
pub const RESOLVER_DEV: &str = "expdns0";
pub const VETH_SUPERNET: &str = "10.200.0.0/16";

/// Never reachable from a guest (besides the resolver, allowed first).
pub const BLOCKED_V4: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.0.0.0/24",
    "192.168.0.0/16",
    "198.18.0.0/15",
    "224.0.0.0/4",
    "240.0.0.0/4",
];
pub const BLOCKED_PORTS: &[u16] = &[25, 465, 587];

/// One VM's slot in the veth supernet: a /30 per slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot(pub u32);

impl Slot {
    pub fn netns(self) -> String {
        format!("expvm{}", self.0)
    }
    pub fn host_veth(self) -> String {
        format!("{HOST_VETH_PREFIX}{}", self.0)
    }
    fn addr(self, host: u32) -> String {
        let n = self.0 * 4 + host;
        format!("10.200.{}.{}", n >> 8, n & 255)
    }
    pub fn host_ip(self) -> String {
        self.addr(1)
    }
    pub fn ns_ip(self) -> String {
        self.addr(2)
    }
}

/// The ruleset inside one VM's netns.
pub fn vm_ruleset(resolver_ip: &str, host_addresses: &[String]) -> String {
    let mut blocked: Vec<String> = BLOCKED_V4.iter().map(|s| s.to_string()).collect();
    blocked.extend(host_addresses.iter().cloned());
    let ports = BLOCKED_PORTS.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
    format!(
        r#"table inet {VM_TABLE}
delete table inet {VM_TABLE}
table inet {VM_TABLE} {{
	counter egress {{ }}
	counter dropped {{ }}
	set blocked4 {{
		type ipv4_addr
		flags interval
		elements = {{ {blocked} }}
	}}
	chain input {{
		type filter hook input priority 0; policy drop;
		iifname "lo" accept
		iifname "{NS_VETH}" ct state established,related accept
	}}
	chain forward {{
		type filter hook forward priority 0; policy drop;
		iifname "{NS_VETH}" oifname "{TAP}" ct state established,related accept
		iifname "{TAP}" oifname "{NS_VETH}" jump guest_out
	}}
	chain guest_out {{
		meta nfproto ipv6 counter name dropped drop
		ip daddr {resolver_ip} meta l4proto {{ tcp, udp }} th dport 53 counter name egress accept
		meta l4proto {{ tcp, udp }} th dport {{ 53, 853 }} counter name dropped drop
		ip daddr @blocked4 counter name dropped drop
		tcp dport {{ {ports} }} counter name dropped drop
		counter name egress accept
	}}
	chain postrouting {{
		type nat hook postrouting priority 100; policy accept;
		oifname "{NS_VETH}" masquerade
	}}
}}
table netdev {TAP_TABLE}
delete table netdev {TAP_TABLE}
table netdev {TAP_TABLE} {{
	counter spoofed {{ }}
	chain ingress {{
		type filter hook ingress device "{TAP}" priority 0; policy drop;
		ether saddr != {GUEST_MAC} counter name spoofed drop
		ether type arp arp htype 1 arp ptype ip arp saddr ether {GUEST_MAC} arp saddr ip {GUEST_IP} accept
		ether type ip ip saddr {GUEST_IP} accept
		counter name spoofed drop
	}}
}}
"#,
        blocked = blocked.join(", "),
    )
}

/// The ruleset in the host's namespace (once per box): guests reach the
/// resolver and the uplink, nothing else on the host, never each other.
pub fn host_ruleset(uplink: &str, resolver_ip: &str) -> String {
    format!(
        r#"table inet {HOST_TABLE}
delete table inet {HOST_TABLE}
table inet {HOST_TABLE} {{
	chain input {{
		type filter hook input priority 0; policy accept;
		iifname "{HOST_VETH_PREFIX}*" ip daddr {resolver_ip} meta l4proto {{ tcp, udp }} th dport 53 accept
		iifname "{HOST_VETH_PREFIX}*" drop
	}}
	chain forward {{
		type filter hook forward priority 0; policy accept;
		iifname "{HOST_VETH_PREFIX}*" oifname "{uplink}" accept
		iifname "{uplink}" oifname "{HOST_VETH_PREFIX}*" ct state established,related accept
		iifname "{HOST_VETH_PREFIX}*" drop
		oifname "{HOST_VETH_PREFIX}*" drop
	}}
	chain postrouting {{
		type nat hook postrouting priority 100; policy accept;
		oifname "{uplink}" ip saddr {VETH_SUPERNET} masquerade
	}}
}}
"#
    )
}

/// Once per boot of the box: forwarding, the resolver's address, the host ruleset file.
pub fn host_setup(net: &Network, ruleset_path: &str) -> Vec<Cmd> {
    match net {
        Network::Netns { resolver_ip, .. } => vec![
            Cmd::new("sysctl", &["-qw", "net.ipv4.ip_forward=1"]),
            Cmd::new("ip", &["link", "add", RESOLVER_DEV, "type", "dummy"]),
            Cmd::new("ip", &["addr", "replace", &format!("{resolver_ip}/32"), "dev", RESOLVER_DEV]),
            Cmd::new("ip", &["link", "set", RESOLVER_DEV, "up"]),
            Cmd::new("nft", &["-f", ruleset_path]),
        ],
        Network::Test { .. } => vec![],
    }
}

/// Create one VM's netns (`ruleset_path` holds [`vm_ruleset`]).
pub fn vm_setup(slot: Slot, uid: u32, gid: u32, ruleset_path: &str) -> Vec<Cmd> {
    let ns = slot.netns();
    let hv = slot.host_veth();
    let n = |args: &[&str]| {
        let mut a = vec!["-n", ns.as_str()];
        a.extend_from_slice(args);
        Cmd::new("ip", &a)
    };
    vec![
        Cmd::new("ip", &["netns", "add", &ns]),
        Cmd::new("ip", &["link", "add", &hv, "type", "veth", "peer", "name", NS_VETH, "netns", &ns]),
        Cmd::new("ip", &["addr", "add", &format!("{}/30", slot.host_ip()), "dev", &hv]),
        Cmd::new("ip", &["link", "set", &hv, "up"]),
        n(&["link", "set", "lo", "up"]),
        n(&["addr", "add", &format!("{}/30", slot.ns_ip()), "dev", NS_VETH]),
        n(&["link", "set", NS_VETH, "up"]),
        n(&["route", "add", "default", "via", &slot.host_ip()]),
        n(&["tuntap", "add", "dev", TAP, "mode", "tap", "user", &uid.to_string(), "group", &gid.to_string()]),
        n(&["addr", "add", &format!("{GATEWAY_IP}/30"), "dev", TAP]),
        n(&["link", "set", TAP, "up"]),
        Cmd::new("sysctl", &["-qw", "net.ipv4.ip_forward=1"]).in_netns(&ns),
        Cmd::new("nft", &["-f", ruleset_path]).in_netns(&ns),
    ]
}

/// Remove one VM's netns. The veth goes by name first: the kernel clears a
/// deleted netns in the background, and a new one needs the name at once.
pub fn vm_teardown(slot: Slot) -> Vec<Cmd> {
    vec![
        Cmd::new("ip", &["link", "del", &slot.host_veth()]),
        Cmd::new("ip", &["netns", "del", &slot.netns()]),
    ]
}

/// Read the egress counter.
pub fn egress_counter_cmd(slot: Slot) -> Cmd {
    Cmd::new("nft", &["-j", "list", "counter", "inet", VM_TABLE, "egress"]).in_netns(&slot.netns())
}

/// Bytes out of `nft -j list counter …`.
pub fn parse_counter_bytes(json: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("nftables")?
        .as_array()?
        .iter()
        .find_map(|e| e.get("counter")?.get("bytes")?.as_u64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_get_disjoint_slash_30s() {
        assert_eq!((Slot(0).host_ip(), Slot(0).ns_ip()), ("10.200.0.1".into(), "10.200.0.2".into()));
        assert_eq!((Slot(64).host_ip(), Slot(64).ns_ip()), ("10.200.1.1".into(), "10.200.1.2".into()));
        assert_eq!(Slot(1023).ns_ip(), "10.200.15.254");
        assert!(Slot(1023).host_veth().len() <= 15, "IFNAMSIZ");
    }

    #[test]
    fn the_vm_ruleset_holds_the_egress_policy() {
        let r = vm_ruleset("10.199.0.1", &["203.0.113.7".into()]);
        // DNS to the resolver is allowed BEFORE the private ranges drop it.
        let dns = r.find("ip daddr 10.199.0.1 meta l4proto { tcp, udp } th dport 53").unwrap();
        let blocked = r.find("ip daddr @blocked4").unwrap();
        assert!(dns < blocked);
        for net in ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "100.64.0.0/10", "203.0.113.7"] {
            assert!(r.contains(net), "{net}");
        }
        assert!(r.contains("tcp dport { 25, 465, 587 } counter name dropped drop"));
        assert!(r.contains("th dport { 53, 853 } counter name dropped drop"));
        assert!(r.contains("meta nfproto ipv6 counter name dropped drop"));
        // Nothing comes in that the guest did not start.
        assert!(r.contains("policy drop;\n\t\tiifname \"eg0\" oifname \"tap0\" ct state established,related accept"));
        assert!(r.contains("counter name egress accept\n\t}"));
    }

    #[test]
    fn the_tap_takes_only_the_guests_own_mac_and_ip() {
        let r = vm_ruleset("10.199.0.1", &[]);
        let tap = &r[r.find("table netdev exp_vm_tap {").expect("the tap table")..];
        assert!(tap.contains("type filter hook ingress device \"tap0\" priority 0; policy drop;"));
        assert!(tap.contains("ether saddr != 06:00:ac:10:00:02 counter name spoofed drop"));
        assert!(tap.contains("arp saddr ether 06:00:ac:10:00:02 arp saddr ip 172.16.0.2 accept"));
        assert!(tap.contains("ether type ip ip saddr 172.16.0.2 accept\n\t\tcounter name spoofed drop"));
        assert!(!tap.contains("ip6"), "IPv6 falls to the drop policy");
    }

    #[test]
    fn the_host_ruleset_isolates_vms_from_each_other_and_the_host() {
        let r = host_ruleset("enp5s0", "10.199.0.1");
        assert!(r.contains("iifname \"expv*\" drop"));
        assert!(r.contains("oifname \"expv*\" drop"));
        assert!(r.contains("oifname \"enp5s0\" ip saddr 10.200.0.0/16 masquerade"));
    }

    #[test]
    fn netns_setup_order() {
        let cmds = vm_setup(Slot(3), 900003, 900000, "/srv/vms/a/netns.nft");
        let text: Vec<String> = cmds.iter().map(|c| c.to_string()).collect();
        assert_eq!(text[0], "ip netns add expvm3");
        assert_eq!(text[1], "ip link add expv3 type veth peer name eg0 netns expvm3");
        assert!(text.contains(&"ip -n expvm3 tuntap add dev tap0 mode tap user 900003 group 900000".to_string()));
        assert_eq!(text.last().unwrap(), "ip netns exec expvm3 nft -f /srv/vms/a/netns.nft");
        assert_eq!(vm_teardown(Slot(3))[1].to_string(), "ip netns del expvm3");
    }

    #[test]
    fn parses_nft_counter_json() {
        let j = r#"{"nftables": [{"metainfo": {"version": "1.1.3"}}, {"counter": {"family": "inet", "name": "egress", "table": "exp_vm", "handle": 1, "packets": 12, "bytes": 3456}}]}"#;
        assert_eq!(parse_counter_bytes(j), Some(3456));
        assert_eq!(parse_counter_bytes("{}"), None);
    }
}
