//! A single Android VPN can be active. Keep the exit address only for its
//! matching network and ignore late HTTP responses after a network change.
use std::sync::Mutex;

pub const LIMIT: i32 = 64;
pub const V4: u8 = 1;
pub const V6: u8 = 2;
const REFRESH_MS: i64 = 300_000;
const RETRY_MS: i64 = 30_000;
const IPV4_URL: &str = "https://api.ipify.org/";
const IPV6_URL: &str = "https://api6.ipify.org/";

pub static EXIT: Mutex<Lookup> = Mutex::new(Lookup::new());

#[derive(Debug, PartialEq)]
pub enum Step {
    Fetch(&'static str),
    Show(String),
}

pub struct Lookup {
    generation: i64,
    url: Option<&'static str>,
    attempts: u8,
    retry_at: i64,
    pending: bool,
    address: Option<String>,
}

impl Lookup {
    const fn new() -> Self {
        Self {
            generation: 0,
            url: None,
            attempts: 0,
            retry_at: 0,
            pending: false,
            address: None,
        }
    }

    // A callback for the same Network passes its existing generation. A
    // replacement Network starts at zero, even if the routes look identical.
    pub fn bind(&mut self, previous: i64, addresses: u8, defaults: u8) -> i64 {
        let url = match addresses & defaults {
            a if a & V4 != 0 => Some(IPV4_URL),
            a if a & V6 != 0 => Some(IPV6_URL),
            _ => None,
        };
        if previous != 0 && self.generation != previous {
            return 0;
        }
        if previous == 0 || self.url != url {
            *self = Self {
                generation: self.generation.wrapping_add(1).max(1),
                url,
                ..Self::new()
            };
        }
        if url.is_some() {
            self.generation
        } else {
            0
        }
    }

    pub fn poll(&mut self, generation: i64, now: i64) -> Step {
        if let Some(url) = self.url.filter(|_| generation == self.generation) {
            // Only a visible, enabled IP field calls poll.
            if !self.pending
                && now >= self.retry_at
                && (self.address.is_some() || self.attempts >= 2)
            {
                self.address = None;
                self.attempts = 0;
            }
            if let Some(ip) = &self.address {
                return Step::Show(ip.clone());
            }
            if self.pending {
                return Step::Show("…".into());
            }
            if self.attempts < 2 && now >= self.retry_at {
                self.pending = true;
                self.attempts += 1;
                return Step::Fetch(url);
            }
        }
        Step::Show("—".into())
    }

    pub fn complete(&mut self, generation: i64, now: i64, data: &[u8]) {
        if self.generation != generation || !self.pending {
            return;
        }
        self.pending = false;
        self.retry_at = now.saturating_add(RETRY_MS);
        self.address = crate::status::public_ip(data)
            .filter(|ip| ip.contains(':') == (self.url == Some(IPV6_URL)));
        if self.address.is_some() || self.attempts >= 2 {
            self.retry_at = now.saturating_add(REFRESH_MS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_route_required_and_duplicate_callbacks_do_not_restart() {
        let mut probe = Lookup::new();
        assert_eq!(probe.bind(0, V4, V6), 0);
        let id = probe.bind(0, V4 | V6, V4 | V6);
        assert_eq!(probe.poll(id, 0), Step::Fetch(IPV4_URL));
        assert_eq!(probe.bind(id, V4, V4), id);
        assert_eq!(probe.poll(id, 1000), Step::Show("…".into()));
        probe.complete(id, 1500, b"8.8.8.8");
        assert_eq!(probe.poll(id, 65000), Step::Show("8.8.8.8".into()));
        assert_eq!(probe.poll(id, 301499), Step::Show("8.8.8.8".into()));
        assert_eq!(probe.poll(id, 301500), Step::Fetch(IPV4_URL));
        probe.complete(id, 301600, b"1.1.1.1");
        assert_eq!(probe.poll(id, 301700), Step::Show("1.1.1.1".into()));
        assert_eq!(probe.bind(id, 0, 0), 0);
        assert_eq!(probe.poll(id, 66000), Step::Show("—".into()));
    }

    #[test]
    fn one_retry_and_no_stale_response_after_reconnect() {
        let mut probe = Lookup::new();
        let old = probe.bind(0, V4, V4);
        assert_eq!(probe.poll(old, 0), Step::Fetch(IPV4_URL));
        let new = probe.bind(0, V6, V6);
        assert_eq!(probe.poll(new, 10), Step::Fetch(IPV6_URL));
        probe.complete(old, 15, b"8.8.8.8");
        assert_eq!(probe.poll(new, 15), Step::Show("…".into()));
        probe.complete(new, 20, b"8.8.8.8");
        assert_eq!(probe.poll(new, 30019), Step::Show("—".into()));
        assert_eq!(probe.poll(new, 30020), Step::Fetch(IPV6_URL));
        probe.complete(new, 30100, b"not an IP");
        assert_eq!(probe.poll(new, 80000), Step::Show("—".into()));
    }
}
