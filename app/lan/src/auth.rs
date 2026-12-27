//! CSPRNG 4-digit Session PIN generation, constant-time Bearer token verification,
//! and per-IP rate limiting (`5` failures -> `30s` lockout, injectable in tests).

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use subtle::ConstantTimeEq;

use crate::LanError;

/// Generates a cryptographically random 4-digit Session PIN (`"0000"`..`"9999"`)
/// using OS CSPRNG (`getrandom`) with rejection sampling to avoid modulo bias.
pub fn generate_session_pin() -> Result<String, LanError> {
    let mut buf = [0u8; 2];
    loop {
        getrandom::fill(&mut buf)
            .map_err(|err| LanError::Rng(format!("CSPRNG failed while generating PIN: {err}")))?;
        let raw = u16::from_le_bytes(buf);
        // 60_000 is the largest multiple of 10_000 fitting in u16 (0..=65_535).
        if raw < 60_000 {
            return Ok(format!("{:04}", raw % 10_000));
        }
    }
}

/// Generates a 16-hex-character CSPRNG nonce (8 random bytes) for UDP probes
/// and filter bundle IDs.
pub fn generate_hex_nonce() -> Result<String, LanError> {
    let mut buf = [0u8; 8];
    getrandom::fill(&mut buf)
        .map_err(|err| LanError::Rng(format!("CSPRNG failed while generating nonce: {err}")))?;
    let mut out = String::with_capacity(16);
    for byte in buf {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

/// Returns `true` iff `pin` is strictly 4 ASCII digits.
#[must_use]
pub fn is_valid_pin_format(pin: &str) -> bool {
    pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Constant-time verification of `Authorization: Bearer <pin>`.
///
/// Never performs an early-return byte comparison.
#[must_use]
pub fn verify_bearer_pin(auth_header: Option<&str>, expected_pin: &str) -> bool {
    let Some(header) = auth_header else {
        return false;
    };
    let Some(token) = header.strip_prefix("Bearer ") else {
        return false;
    };
    let provided = token.trim().as_bytes();
    let expected = expected_pin.as_bytes();
    if expected.is_empty() {
        return false;
    }
    // Always compare equal-length fixed buffers in constant time when lengths match;
    // `subtle::ConstantTimeEq` compares every byte without early return.
    bool::from(provided.ct_eq(expected))
}

#[derive(Debug, Clone)]
struct IpAuthState {
    failures: u32,
    locked_until: Option<Instant>,
}

/// Per-IP authentication failure tracker and lockout enforcer.
#[derive(Debug)]
pub struct IpRateLimiter {
    max_attempts: u32,
    lockout_duration: Duration,
    entries: HashMap<IpAddr, IpAuthState>,
}

impl IpRateLimiter {
    /// Creates a new rate limiter locking out an IP for `lockout_duration`
    /// after `max_attempts` consecutive failed attempts.
    #[must_use]
    pub fn new(max_attempts: u32, lockout_duration: Duration) -> Self {
        Self {
            max_attempts: max_attempts.max(1),
            lockout_duration,
            entries: HashMap::new(),
        }
    }

    /// Checks whether `ip` is currently locked out at `now`.
    ///
    /// Returns `Ok(())` if allowed, or `Err(remaining)` if locked out (`429`).
    pub fn check(&mut self, ip: IpAddr, now: Instant) -> Result<(), Duration> {
        let Some(entry) = self.entries.get_mut(&ip) else {
            return Ok(());
        };
        if let Some(until) = entry.locked_until {
            if now < until {
                return Err(until.saturating_duration_since(now));
            }
            // Lockout expired: reset failure counter.
            entry.failures = 0;
            entry.locked_until = None;
        }
        Ok(())
    }

    /// Records a failed authentication attempt for `ip` at `now`.
    ///
    /// Returns `Some(lockout_duration)` if this attempt triggered a lockout.
    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) -> Option<Duration> {
        let entry = self.entries.entry(ip).or_insert(IpAuthState {
            failures: 0,
            locked_until: None,
        });
        entry.failures = entry.failures.saturating_add(1);
        if entry.failures >= self.max_attempts {
            entry.locked_until = Some(now + self.lockout_duration);
            Some(self.lockout_duration)
        } else {
            None
        }
    }

    /// Clears failure history for `ip` after a successful authentication.
    pub fn record_success(&mut self, ip: IpAddr) {
        self.entries.remove(&ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn generated_pin_is_four_digits() {
        for _ in 0..32 {
            let pin = generate_session_pin().expect("CSPRNG PIN");
            assert!(is_valid_pin_format(&pin), "unexpected PIN '{pin}'");
        }
    }

    #[test]
    fn bearer_pin_verification_constant_time() {
        assert!(verify_bearer_pin(Some("Bearer 4829"), "4829"));
        assert!(!verify_bearer_pin(Some("Bearer 4828"), "4829"));
        assert!(!verify_bearer_pin(Some("Basic 4829"), "4829"));
        assert!(!verify_bearer_pin(Some("Bearer 48290"), "4829"));
        assert!(!verify_bearer_pin(None, "4829"));
    }

    #[test]
    fn rate_limiter_locks_out_after_five_failures_and_recovers() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let lockout = Duration::from_secs(30);
        let mut limiter = IpRateLimiter::new(5, lockout);
        let t0 = Instant::now();

        for attempt in 1..=4 {
            assert!(limiter.check(ip, t0).is_ok());
            assert!(
                limiter.record_failure(ip, t0).is_none(),
                "attempt {attempt} should not lock out yet"
            );
        }
        assert!(limiter.check(ip, t0).is_ok());
        assert_eq!(limiter.record_failure(ip, t0), Some(lockout));

        // Now locked out.
        assert!(limiter.check(ip, t0 + Duration::from_secs(10)).is_err());

        // Different IP is unaffected.
        let other = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
        assert!(limiter.check(other, t0 + Duration::from_secs(10)).is_ok());

        // After lockout expires, access is restored.
        assert!(limiter.check(ip, t0 + lockout).is_ok());
    }
}
