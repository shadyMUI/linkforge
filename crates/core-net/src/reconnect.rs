//! Reconnect backoff (ARCHITECTURE §5.4).
//!
//! 0 ms, 250 ms, 500 ms, 1 s, 2 s, then 4 s capped at 5 s, with ±10 % jitter.

use crate::endpoint::SERVER_NAME;
use crate::error::NetError;
use quinn::{Connection, Endpoint};
use std::net::SocketAddr;
use std::time::Duration;

const JITTER_RATIO: f64 = 0.10;

/// Exponentially growing backoff with jitter.
#[derive(Debug, Clone)]
pub struct Backoff {
    attempt: u32,
}

impl Backoff {
    /// Start a fresh sequence.
    #[must_use]
    pub fn new() -> Self {
        Self { attempt: 0 }
    }

    /// Number of delays produced so far.
    #[must_use]
    pub const fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Reset after a successful connection.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// Next delay.
    pub fn delay(&mut self) -> Duration {
        self.attempt = self.attempt.saturating_add(1);
        match self.attempt {
            1 => Duration::ZERO,
            2 => jittered(Duration::from_millis(250)),
            3 => jittered(Duration::from_millis(500)),
            4 => jittered(Duration::from_secs(1)),
            5 => jittered(Duration::from_secs(2)),
            _ => jittered(Duration::from_secs(4)).min(Duration::from_secs(5)),
        }
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

fn jittered(base: Duration) -> Duration {
    let ratio = 1.0 + (rand::random::<f64>() * 2.0 - 1.0) * JITTER_RATIO;
    base.mul_f64(ratio)
}

/// Dial until connected or the attempt budget is spent.
pub async fn connect_with_retry(
    endpoint: &Endpoint,
    addr: SocketAddr,
    attempts: u32,
) -> Result<Connection, NetError> {
    let mut backoff = Backoff::new();
    let mut last_error = None;

    for _ in 0..attempts.max(1) {
        let delay = backoff.delay();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        match endpoint.connect(addr, SERVER_NAME) {
            Ok(connecting) => match connecting.await {
                Ok(connection) => return Ok(connection),
                Err(err) => last_error = Some(NetError::Connection(err)),
            },
            Err(err) => last_error = Some(NetError::Connect(err)),
        }
    }

    Err(last_error.unwrap_or(NetError::Timeout(Duration::from_secs(30))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_grows_and_caps() {
        let mut backoff = Backoff::new();
        assert_eq!(backoff.delay(), Duration::ZERO);
        let second = backoff.delay();
        assert!(second >= Duration::from_millis(225) && second <= Duration::from_millis(275));
        let third = backoff.delay();
        assert!(third >= Duration::from_millis(450) && third <= Duration::from_millis(550));
        let fourth = backoff.delay();
        assert!(fourth >= Duration::from_millis(900) && fourth <= Duration::from_millis(1100));
        let fifth = backoff.delay();
        assert!(fifth >= Duration::from_millis(1800) && fifth <= Duration::from_millis(2200));
        for _ in 0..10 {
            let delay = backoff.delay();
            assert!(delay <= Duration::from_secs(5));
            assert!(delay >= Duration::from_millis(3600));
        }
        backoff.reset();
        assert_eq!(backoff.attempt(), 0);
        assert_eq!(backoff.delay(), Duration::ZERO);
    }

    #[tokio::test]
    async fn fails_after_attempt_budget() {
        let endpoint = Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = "127.0.0.1:9".parse().unwrap();
        let result = connect_with_retry(&endpoint, addr, 2).await;
        assert!(result.is_err());
    }
}
