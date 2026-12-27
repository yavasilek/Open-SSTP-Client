//! Lifecycle shared by the Android bridge and deterministic tests. One run
//! owns one immutable profile. No retry state is persisted in a profile.
use crate::{config::Profile, Result};
use std::time::Duration;

pub struct Failure {
    pub message: String,
    pub established: bool,
}

pub trait Platform {
    fn stopping(&mut self) -> Result<bool>;
    fn attempt(&mut self, cfg: &Profile) -> Result<Option<Failure>>;
    fn notify(&mut self, message: &str, retry: bool) -> Result<()>;
    fn wait(&mut self, interval: Duration) -> Result<()>;
    fn handover(&mut self) -> Result<bool> {
        Ok(false)
    }
}

pub fn supervise(cfg: &Profile, platform: &mut impl Platform) -> Result<()> {
    let limit = if cfg.flag("RECONNECTION_ENABLED") {
        cfg.int("RECONNECTION_COUNT")
    } else {
        0
    };
    let interval = Duration::from_secs(cfg.int("RECONNECTION_INTERVAL").max(0) as u64);
    let mut remaining = limit;
    while !platform.stopping()? {
        let result = platform.attempt(cfg)?;
        if platform.handover()? && !platform.stopping()? {
            platform.notify("VPN: Network changed, reconnecting", true)?;
            continue;
        }
        let Some(failure) = result else {
            break;
        };
        if platform.stopping()? {
            break;
        }
        platform.notify(&failure.message, false)?;
        if failure.established {
            remaining = limit;
        }
        if remaining <= 0 {
            break;
        }
        remaining -= 1;
        platform.notify(
            &format!(
                "Reconnecting in {} s (attempt {} of {limit})",
                interval.as_secs(),
                limit - remaining
            ),
            true,
        )?;
        platform.wait(interval)?;
        platform.handover()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake {
        attempts: usize,
        established: Option<usize>,
        cancel: bool,
        waits: usize,
        changed: bool,
        messages: Vec<String>,
    }
    impl Platform for Fake {
        fn stopping(&mut self) -> Result<bool> {
            Ok(self.cancel && self.waits > 0)
        }
        fn attempt(&mut self, _: &Profile) -> Result<Option<Failure>> {
            self.attempts += 1;
            Ok(Some(Failure {
                message: "Connection closed".into(),
                established: self.established == Some(self.attempts),
            }))
        }
        fn handover(&mut self) -> Result<bool> {
            Ok(std::mem::take(&mut self.changed))
        }
        fn notify(&mut self, message: &str, _: bool) -> Result<()> {
            self.messages.push(message.into());
            Ok(())
        }
        fn wait(&mut self, interval: Duration) -> Result<()> {
            assert_eq!(interval, Duration::from_secs(10));
            self.waits += 1;
            Ok(())
        }
    }
    #[test]
    fn network_replacement_reopens_once_without_ordinary_retries() {
        let mut phone = Fake {
            changed: true,
            ..Fake::default()
        };
        supervise(&Profile::default(), &mut phone).unwrap();
        assert_eq!((phone.attempts, phone.waits), (2, 0));
        assert_eq!(
            phone.messages,
            ["VPN: Network changed, reconnecting", "Connection closed"]
        );
    }
    #[test]
    fn bounded_retries_reset_only_after_establishment() {
        let mut cfg = Profile::default();
        let mut off = Fake::default();
        supervise(&cfg, &mut off).unwrap();
        assert_eq!((off.attempts, off.waits), (1, 0));
        cfg.boolean_setting
            .insert("RECONNECTION_ENABLED".into(), true);
        let mut on = Fake {
            established: Some(3),
            ..Fake::default()
        };
        supervise(&cfg, &mut on).unwrap();
        assert_eq!((on.attempts, on.waits), (6, 5));
        assert!(on.messages[5].contains("attempt 1 of 3"));
    }
    #[test]
    fn disconnect_during_wait_prevents_next_socket() {
        let mut cfg = Profile::default();
        cfg.boolean_setting
            .insert("RECONNECTION_ENABLED".into(), true);
        let mut fake = Fake {
            cancel: true,
            ..Fake::default()
        };
        supervise(&cfg, &mut fake).unwrap();
        assert_eq!((fake.attempts, fake.waits), (1, 1));
    }
}
