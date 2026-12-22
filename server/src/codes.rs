//! Household codes, and the limit on guessing them.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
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
/// Wrong codes allowed per window from one address, and from everyone together.
const PER_ADDRESS: u32 = 10;
const CEILING: u32 = 300;

/// Where a request came from, or None without Railway in front, as in local development.
///
/// Only `X-Real-IP` can be trusted: Railway's edge replaces whatever the client sent. It takes the visitor's address
/// from `CF-Connecting-IP` when Cloudflare is the one connecting. `CF-Connecting-IP` itself is passed on unchecked, so
/// anyone who goes around Cloudflare can forge it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Address(Option<IpAddr>);

impl Address {
    pub fn of(headers: &HeaderMap) -> Self {
        let ip = headers.get("x-real-ip").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<IpAddr>().ok());
        Address(ip.map(|ip| match ip.to_canonical() {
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
    by_address: HashMap<Address, u32>,
    /// Addresses where someone is logged in. The ceiling doesn't apply to them, so an attack from elsewhere can't keep
    /// a family from logging in at home.
    homes: HashSet<Address>,
}

impl Guesses {
    pub fn new(now: Instant) -> Self {
        Guesses(Mutex::new(Counts { since: now, total: 0, by_address: HashMap::new(), homes: HashSet::new() }))
    }

    /// Whether `from` may try a code. It counts as wrong until `was_right`, so that many tries at once don't slip through.
    pub fn allow(&self, from: Address, now: Instant) -> bool {
        let mut c = self.0.lock().unwrap();
        if now.duration_since(c.since) >= WINDOW {
            (c.since, c.total) = (now, 0);
            c.by_address.clear();
        }
        let used = c.by_address.get(&from).copied().unwrap_or(0);
        if used >= PER_ADDRESS || (c.total >= CEILING && !c.homes.contains(&from)) {
            return false;
        }
        c.by_address.insert(from, used + 1);
        c.total += 1;
        true
    }

    pub fn was_right(&self, from: Address) {
        let mut c = self.0.lock().unwrap();
        // Both are already gone if a new window started meanwhile.
        if let Some(used) = c.by_address.get_mut(&from).filter(|used| **used > 0) {
            *used -= 1;
            c.total -= 1;
        }
    }

    pub fn logged_in(&self, from: Address) {
        self.0.lock().unwrap().homes.insert(from);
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
            assert!(guesses.allow(a, start));
        }
        assert!(!guesses.allow(a, start + WINDOW / 2));
        assert!(guesses.allow(a, start + WINDOW));
    }

    #[test]
    fn right_codes_do_not_count() {
        let now = Instant::now();
        let (guesses, a) = (Guesses::new(now), from("192.0.2.1"));
        for _ in 0..2 * CEILING {
            assert!(guesses.allow(a, now));
            guesses.was_right(a);
        }
    }
}
