//! Household codes, and the limit on guessing them.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use ipnet::IpNet;
use rand::seq::IndexedRandom;

/// Without 0/O and 1/I/L, which look alike.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A new random code, like "ABCD-2345". `rand::rng` is cryptographically secure and seeded by the system.
pub fn generate() -> String {
    let mut rng = rand::rng();
    let code: String = (0..8).map(|_| *ALPHABET.choose(&mut rng).unwrap() as char).collect();
    format!("{}-{}", &code[..4], &code[4..])
}

/// What was typed, in the form `generate` makes, if it can be such a code.
pub fn normalize(typed: &str) -> Option<String> {
    let code: String = typed.chars().filter(|c| *c != '-' && !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
    let fits = code.len() == 8 && code.bytes().all(|b| ALPHABET.contains(&b));
    fits.then(|| format!("{}-{}", &code[..4], &code[4..]))
}

const WINDOW: Duration = Duration::from_secs(10 * 60);
/// Wrong codes allowed per window from one address, from one where someone is logged in, and from everyone together.
const PER_ADDRESS: u32 = 10;
const PER_HOME: u32 = 60;
const CEILING: u32 = 300;

/// Where a request came from, or None when that isn't known: without Railway in front, as in local development, or when
/// all we have is Cloudflare's own address, which any number of visitors share.
///
/// Only `X-Real-IP` can be trusted: Railway's edge replaces whatever the client sent. It takes the visitor's address
/// from `CF-Connecting-IP` when Cloudflare is the one connecting, which Railway only confirms over IPv4.
/// `CF-Connecting-IP` itself is passed on unchecked, so anyone who goes around Cloudflare can forge it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Address(Option<IpAddr>);

/// https://www.cloudflare.com/ips
static CLOUDFLARE: LazyLock<Vec<IpNet>> = LazyLock::new(|| {
    "173.245.48.0/20 103.21.244.0/22 103.22.200.0/22 103.31.4.0/22 141.101.64.0/18 108.162.192.0/18 190.93.240.0/20 \
     188.114.96.0/20 197.234.240.0/22 198.41.128.0/17 162.158.0.0/15 104.16.0.0/13 104.24.0.0/14 172.64.0.0/13 \
     131.0.72.0/22 2400:cb00::/32 2606:4700::/32 2803:f800::/32 2405:b500::/32 2405:8100::/32 2a06:98c0::/29 2c0f:f248::/32"
        .split(' ')
        .map(|net| net.parse().unwrap())
        .collect()
});

impl Address {
    pub fn of(headers: &HeaderMap) -> Self {
        let ip = headers.get("x-real-ip").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<IpAddr>().ok());
        let ip = ip.map(|ip| ip.to_canonical()).filter(|ip| !CLOUDFLARE.iter().any(|net| net.contains(ip)));
        Address(ip.map(|ip| match ip {
            // One customer can have a whole /48 to pick addresses from.
            IpAddr::V6(ip) => Ipv6Addr::from_bits(ip.to_bits() & (!0 << 80)).into(),
            ip => ip,
        }))
    }
}

/// Counts wrong codes in memory; there is one server.
pub struct Guesses(Mutex<Counts>);

struct Counts {
    since: Instant,
    total: u32,
    by_address: HashMap<IpAddr, u32>,
    /// Addresses where someone is logged in, other than to a household from a start link. The ceiling doesn't apply to them,
    /// so an attack from elsewhere can't keep a family from logging in at home.
    homes: HashSet<IpAddr>,
}

impl Counts {
    fn allow(&mut self, from: Address, now: Instant) -> bool {
        if now.duration_since(self.since) >= WINDOW {
            (self.since, self.total) = (now, 0);
            self.by_address.clear();
        }
        let used = |ip| self.by_address.get(&ip).copied().unwrap_or(0);
        match from.0 {
            Some(ip) if self.homes.contains(&ip) => used(ip) < PER_HOME,
            Some(ip) => self.total < CEILING && used(ip) < PER_ADDRESS,
            None => self.total < CEILING,
        }
    }
}

impl Guesses {
    pub fn new(now: Instant) -> Self {
        Guesses(Mutex::new(Counts { since: now, total: 0, by_address: HashMap::new(), homes: HashSet::new() }))
    }

    /// Whether `from` may have an answer about a code.
    pub fn allow(&self, from: Address, now: Instant) -> bool {
        self.0.lock().unwrap().allow(from, now)
    }

    /// Count a wrong code. Returns whether it was still allowed, so that of many tries at once only the first few are answered.
    pub fn wrong(&self, from: Address, now: Instant) -> bool {
        let mut c = self.0.lock().unwrap();
        let allowed = c.allow(from, now);
        if allowed {
            c.total += 1;
            if let Some(ip) = from.0 {
                *c.by_address.entry(ip).or_default() += 1;
            }
        }
        allowed
    }

    pub fn logged_in(&self, from: Address) {
        if let Some(ip) = from.0 {
            self.0.lock().unwrap().homes.insert(ip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(ip: &str) -> Address {
        Address::of(&HeaderMap::from_iter([("x-real-ip".parse().unwrap(), ip.parse().unwrap())]))
    }

    #[test]
    fn codes_can_be_typed_loosely() {
        let code = generate();
        assert_eq!(code.len(), 9);
        assert_eq!(normalize(&code), Some(code.clone()));
        for typed in ["abcd-2345", "ABCD2345", " ab cd 23 45 ", "Abcd - 2345"] {
            assert_eq!(normalize(typed).as_deref(), Some("ABCD-2345"), "{typed}");
        }
        for other in ["", "ABCD-234", "ABCD-23456", "ABCD-1234", "ÅBCD-234", "secret-code"] {
            assert_eq!(normalize(other), None, "{other}");
        }
    }

    #[test]
    fn an_ipv6_customer_is_one_address() {
        assert_eq!(from("2001:db8:1:2::3"), from("2001:db8:1:ffff::9"));
        assert_ne!(from("2001:db8:1::3"), from("2001:db8:2::3"));
        assert_eq!(from("::ffff:192.0.2.1"), from("192.0.2.1"));
        assert_ne!(from("192.0.2.1"), from("192.0.2.2"));
    }

    #[test]
    fn an_address_gets_new_tries_after_a_while() {
        let start = Instant::now();
        let (guesses, a) = (Guesses::new(start), from("192.0.2.1"));
        for _ in 0..PER_ADDRESS {
            assert!(guesses.wrong(a, start));
        }
        assert!(!guesses.wrong(a, start));
        assert!(!guesses.allow(a, start + WINDOW / 2));
        assert!(guesses.allow(a, start + WINDOW));
    }

    #[test]
    fn cloudflares_own_addresses_are_nobodys() {
        for ip in ["104.16.0.1", "2606:4700:3030::ac43:a2a1", "::ffff:172.71.255.255", "2a06:98c7::1", "nonsense"] {
            assert_eq!(from(ip), Address(None), "{ip}");
        }
        for ip in ["104.15.255.255", "172.72.0.0", "2606:4701::1"] {
            assert_ne!(from(ip), Address(None), "{ip}");
        }
    }

    #[test]
    fn an_unknown_address_only_has_the_ceiling() {
        let now = Instant::now();
        let (guesses, unknown) = (Guesses::new(now), Address(None));
        guesses.logged_in(unknown);
        for _ in 0..CEILING {
            assert!(guesses.wrong(unknown, now));
        }
        assert!(!guesses.allow(unknown, now), "a login somewhere behind Cloudflare is no way around it");
    }
}
