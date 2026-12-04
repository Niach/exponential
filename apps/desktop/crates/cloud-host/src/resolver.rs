//! The resolver policy (#EXP-2367): guests reach DNS only at our resolver
//! (the egress policy drops 53/853 anywhere else), and the resolver answers
//! NXDOMAIN for mining pools. The daemon writes the unbound include at
//! `<dataDir>/unbound-denylist.conf` on every start (`setup_host`); the box's
//! unbound `include:`s it (README "Box setup"). Not a wall on its own (a
//! miner can dial an IP or tunnel DNS over HTTPS): the miner watchdog is the
//! backstop, this one keeps the casual case out.

/// Mining pools and pool proxies, each with every subdomain. Lower case,
/// no trailing dot. Sorted; the test refuses duplicates.
pub const MINING_POOL_DOMAINS: &[&str] = &[
    "2miners.com",
    "antpool.com",
    "bitfufu.com",
    "btc.com",
    "c3pool.com",
    "c3pool.org",
    "coinhive.com",
    "crypto-pool.fr",
    "cryptoknight.cc",
    "dwarfpool.com",
    "emcd.io",
    "ethermine.org",
    "f2pool.com",
    "flexpool.io",
    "hashcity.org",
    "hashvault.pro",
    "herominers.com",
    "hiveon.com",
    "hiveon.net",
    "k1pool.com",
    "kryptex.network",
    "minergate.com",
    "minexmr.com",
    "mining-dutch.nl",
    "miningpoolhub.com",
    "monerohash.com",
    "moneroocean.stream",
    "nanopool.org",
    "nicehash.com",
    "p2pool.io",
    "poolin.com",
    "prohashing.com",
    "rplant.xyz",
    "slushpool.com",
    "supportxmr.com",
    "unmineable.com",
    "viabtc.com",
    "woolypooly.com",
    "xmrpool.eu",
    "xmrpool.net",
    "zergpool.com",
    "zpool.ca",
];

/// The unbound include: `always_nxdomain` covers the zone and every name under it.
pub fn unbound_denylist() -> String {
    let mut out = String::from("# exponential-cloud-host (#EXP-2367): mining pools answer NXDOMAIN. Generated; do not edit.\nserver:\n");
    for d in MINING_POOL_DOMAINS {
        out.push_str(&format!("\tlocal-zone: \"{d}.\" always_nxdomain\n"));
    }
    out
}

/// Would the resolver refuse `name` (the zone or any name under it)?
pub fn denied(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    MINING_POOL_DOMAINS.iter().any(|d| name == *d || name.ends_with(&format!(".{d}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sorted_lower_case_and_unique() {
        let mut sorted = MINING_POOL_DOMAINS.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, MINING_POOL_DOMAINS);
        assert!(MINING_POOL_DOMAINS.iter().all(|d| *d == d.to_ascii_lowercase() && !d.ends_with('.') && d.contains('.')));
    }

    #[test]
    fn pools_and_their_subdomains_are_denied_lookalikes_are_not() {
        assert!(denied("pool.supportxmr.com"));
        assert!(denied("XMR-EU1.Nanopool.org."));
        assert!(denied("nicehash.com"));
        assert!(!denied("notnicehash.com"), "a suffix match needs the dot");
        assert!(!denied("github.com"));
        assert!(!denied("crates.io"));
    }

    #[test]
    fn the_unbound_include_has_a_zone_per_domain() {
        let conf = unbound_denylist();
        assert!(conf.starts_with("# exponential-cloud-host"));
        assert!(conf.contains("server:\n\tlocal-zone: \"2miners.com.\" always_nxdomain\n"));
        assert_eq!(conf.matches("always_nxdomain").count(), MINING_POOL_DOMAINS.len());
    }
}
