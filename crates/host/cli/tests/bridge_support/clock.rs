#![allow(dead_code)]
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use uniclaviger_data::shapes::Timestamp;
use uniclaviger_host::{HostClock, HostSleeper};

#[derive(Clone)]
pub struct TestClock {
    now: Rc<Cell<i64>>,
    reads: Rc<Cell<usize>>,
}

impl TestClock {
    pub fn new(millis: i64) -> Self {
        Self {
            now: Rc::new(Cell::new(millis)),
            reads: Rc::new(Cell::new(0)),
        }
    }
    pub fn now(&self) -> Timestamp {
        Timestamp::from_millis(self.now.get())
    }
    pub fn set(&self, millis: i64) {
        self.now.set(millis);
    }
    pub fn advance(&self, millis: i64) {
        self.now.set(self.now.get() + millis);
    }
    pub fn reads(&self) -> usize {
        self.reads.get()
    }
}

impl HostClock for TestClock {
    fn now(&self) -> Timestamp {
        self.reads.set(self.reads.get() + 1);
        Timestamp::from_millis(self.now.get())
    }
}

pub struct RecordingSleeper {
    clock: TestClock,
    sleeps: RefCell<Vec<Duration>>,
    advance_by_sleep: bool,
}

impl RecordingSleeper {
    pub fn new(clock: TestClock, advance_by_sleep: bool) -> Self {
        Self {
            clock,
            sleeps: RefCell::new(Vec::new()),
            advance_by_sleep,
        }
    }
    pub fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.borrow().clone()
    }
    pub fn count(&self) -> usize {
        self.sleeps.borrow().len()
    }
}

impl HostSleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
        if self.advance_by_sleep {
            self.clock
                .advance(i64::try_from(duration.as_millis()).unwrap_or(i64::MAX));
        }
    }
}
