//! Host lifecycle stack with declared acquisition/release transitions.
//!
//! Resources are acquired in startup order and released one by one or all at
//! once in strict reverse order (`Vec` stack pop). Start failure, interruption
//! and shutdown all run the same reverse-drain path; a simulated release
//! failure keeps draining the remaining resources so cleanup is complete.

use super::machine::host_lifecycle_flow;

/// Tracks acquired/active/released resources for one Host invocation.
#[derive(Debug, Clone)]
pub struct HostLifecycle {
    state: host_lifecycle_flow::State,
    acquired: Vec<String>,
    active: Vec<String>,
    released: Vec<String>,
    failed: bool,
}

impl HostLifecycle {
    pub fn new() -> Self {
        Self {
            state: host_lifecycle_flow::State::Idle,
            acquired: Vec::new(),
            active: Vec::new(),
            released: Vec::new(),
            failed: false,
        }
    }

    pub fn state(&self) -> host_lifecycle_flow::State {
        self.state
    }

    pub fn acquired(&self) -> &[String] {
        &self.acquired
    }

    pub fn released(&self) -> &[String] {
        &self.released
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    pub fn active_len(&self) -> usize {
        self.active.len()
    }

    /// Acquire one resource, pushing it on the active stack.
    pub fn acquire(&mut self, resource: &str) {
        self.state = self
            .state
            .step(host_lifecycle_flow::Event::Acquire)
            .expect("host_lifecycle_flow declares acquire");
        self.acquired.push(resource.to_string());
        self.active.push(resource.to_string());
    }

    /// Release the most recently acquired active resource.
    pub fn release_one(&mut self) {
        if matches!(
            self.state,
            host_lifecycle_flow::State::Released | host_lifecycle_flow::State::Failed
        ) {
            return;
        }
        self.state = self
            .state
            .step(host_lifecycle_flow::Event::ReleaseOne)
            .expect("host_lifecycle_flow declares release one");
        if let Some(resource) = self.active.pop() {
            self.released.push(resource);
        }
    }

    /// Drain every active resource in reverse acquisition order on shutdown.
    pub fn shutdown(&mut self) -> bool {
        self.drain(host_lifecycle_flow::Event::Shutdown, None)
    }

    /// Same reverse-order drain while simulating one release failure index.
    pub fn shutdown_with_failure(&mut self, fail_at: Option<usize>) -> bool {
        self.drain(host_lifecycle_flow::Event::Shutdown, fail_at)
    }

    /// Start failed: release everything acquired so far in reverse order.
    pub fn fail_start(&mut self) -> bool {
        self.drain(host_lifecycle_flow::Event::FailStart, None)
    }

    /// Interrupted start/operation: release everything acquired so far.
    pub fn interrupt(&mut self) -> bool {
        self.drain(host_lifecycle_flow::Event::Interrupt, None)
    }

    fn drain(&mut self, begin: host_lifecycle_flow::Event, fail_at: Option<usize>) -> bool {
        if matches!(
            self.state,
            host_lifecycle_flow::State::Released | host_lifecycle_flow::State::Failed
        ) {
            return !self.failed;
        }
        let next = self
            .state
            .step(begin)
            .expect("host_lifecycle_flow declares drain entry");
        self.state = next;
        if next == host_lifecycle_flow::State::Released {
            return true;
        }
        let mut index = 0usize;
        let mut failed = false;
        while let Some(resource) = self.active.pop() {
            let this_failed = fail_at == Some(index);
            let event = if this_failed {
                host_lifecycle_flow::Event::ReleaseError
            } else {
                host_lifecycle_flow::Event::ReleaseOne
            };
            self.state = self
                .state
                .step(event)
                .expect("host_lifecycle_flow declares draining release");
            if this_failed {
                failed = true;
            }
            self.released.push(resource);
            index += 1;
        }
        let finish = if failed {
            host_lifecycle_flow::Event::DrainFailed
        } else {
            host_lifecycle_flow::Event::Drained
        };
        self.state = self
            .state
            .step(finish)
            .expect("host_lifecycle_flow declares drain completion");
        self.failed = failed;
        !failed
    }
}

impl Default for HostLifecycle {
    fn default() -> Self {
        Self::new()
    }
}
