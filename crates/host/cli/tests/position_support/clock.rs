//! Deterministic clock, sleeper and fixed chain values for position tests.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use uniclaviger_data::shapes::Timestamp;
use uniclaviger_host::{HostClock, HostSleeper};

pub const FIXED_NOW_MILLIS: i64 = 1_700_000_000_000;
pub const FIXED_SLOT: u64 = 483_058_428;
pub const FIXED_BLOCKHASH: &str = "11111111111111111111111111111111";
pub const FIXED_LAST_VALID_BLOCK_HEIGHT: u64 = 1_000;
pub const FIXED_BLOCK_HEIGHT: u64 = 900;
pub const FIXED_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
pub const FIXED_NONCE: &str = "00000000000000000000000000000001";
pub const FIXED_REQUEST_ID: &str = "req-position-harness";
pub const FIXED_CONFIRMATION_DIGEST_BYTES: [u8; 32] = [0x5a; 32];
pub const PREVIEW_TTL_MILLIS: i64 = 300_000;

/// Timestamp used by every offline position harness clock unless a test
/// deliberately advances it.
pub fn fixed_now() -> Timestamp {
    Timestamp::from_millis(FIXED_NOW_MILLIS)
}

/// Deterministic nonce derived from a small sequence number. It is public test
/// data only and never a secret.
pub fn deterministic_nonce(sequence: u32) -> String {
    format!("{sequence:032x}")
}

#[derive(Debug, Clone)]
enum ClockMode {
    Fixed { millis: i64 },
    Stepping { current: i64, step: i64 },
    Scripted { times: VecDeque<i64>, last: i64 },
}

/// Controlled discrete `HostClock`. Clone shares the same clock state so a
/// caller can advance it while the Host holds another handle.
#[derive(Debug, Clone)]
pub struct TestClock {
    mode: Rc<RefCell<ClockMode>>,
    reads: Rc<Cell<usize>>,
}

impl TestClock {
    pub fn fixed(millis: i64) -> Self {
        Self {
            mode: Rc::new(RefCell::new(ClockMode::Fixed { millis })),
            reads: Rc::new(Cell::new(0)),
        }
    }

    pub fn standard() -> Self {
        Self::fixed(FIXED_NOW_MILLIS)
    }

    /// Advance by `step_millis` on each `now()` read, starting at `start`.
    pub fn stepping(start: i64, step_millis: i64) -> Self {
        assert!(step_millis >= 0, "clock step must not go backwards");
        Self {
            mode: Rc::new(RefCell::new(ClockMode::Stepping {
                current: start,
                step: step_millis,
            })),
            reads: Rc::new(Cell::new(0)),
        }
    }

    /// Return each supplied timestamp in order; reading past the end panics so
    /// an unexpected extra clock read cannot silently succeed.
    pub fn scripted(times: impl IntoIterator<Item = i64>) -> Self {
        let times: VecDeque<i64> = times.into_iter().collect();
        let last = times.back().copied().unwrap_or(FIXED_NOW_MILLIS);
        Self {
            mode: Rc::new(RefCell::new(ClockMode::Scripted { times, last })),
            reads: Rc::new(Cell::new(0)),
        }
    }

    pub fn reads(&self) -> usize {
        self.reads.get()
    }

    pub fn set_millis(&self, millis: i64) {
        *self.mode.borrow_mut() = ClockMode::Fixed { millis };
    }

    pub fn advance_millis(&self, delta: i64) {
        assert!(delta >= 0, "clock must not go backwards");
        let mut mode = self.mode.borrow_mut();
        match &mut *mode {
            ClockMode::Fixed { millis } => *millis += delta,
            ClockMode::Stepping { current, .. } => *current += delta,
            ClockMode::Scripted { last, .. } => *last += delta,
        }
    }
}

impl HostClock for TestClock {
    fn now(&self) -> Timestamp {
        self.reads.set(self.reads.get() + 1);
        let mut mode = self.mode.borrow_mut();
        match &mut *mode {
            ClockMode::Fixed { millis } => Timestamp::from_millis(*millis),
            ClockMode::Stepping { current, step } => {
                let value = *current;
                *current += *step;
                Timestamp::from_millis(value)
            }
            ClockMode::Scripted { times, last } => {
                let value = times
                    .pop_front()
                    .expect("scripted clock read beyond declared times");
                *last = value;
                Timestamp::from_millis(value)
            }
        }
    }
}

/// Fake sleeper that records requested durations without waiting.
#[derive(Debug, Clone, Default)]
pub struct RecordingSleeper {
    sleeps: Rc<RefCell<Vec<Duration>>>,
}

impl RecordingSleeper {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.borrow().clone()
    }

    pub fn count(&self) -> usize {
        self.sleeps.borrow().len()
    }

    pub fn total(&self) -> Duration {
        self.sleeps.borrow().iter().copied().sum()
    }

    pub fn clear(&self) {
        self.sleeps.borrow_mut().clear();
    }
}

impl HostSleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
    }
}
