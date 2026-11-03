#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectPolicy {
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
}

impl ReconnectPolicy {
    pub const fn new(initial_delay_ms: u64, max_delay_ms: u64) -> Self {
        Self {
            initial_delay_ms,
            max_delay_ms,
        }
    }

    fn normalized(self) -> Self {
        let initial = self.initial_delay_ms.max(1);
        Self {
            initial_delay_ms: initial,
            max_delay_ms: self.max_delay_ms.max(initial),
        }
    }
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self::new(250, 30_000)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconnectAction {
    Wait(u64),
    Connect,
}

#[derive(Debug, Clone)]
pub struct ReconnectState {
    policy: ReconnectPolicy,
    attempt: u32,
    retry_at_ms: Option<u64>,
}

impl ReconnectState {
    pub fn new(policy: ReconnectPolicy) -> Self {
        Self {
            policy: policy.normalized(),
            attempt: 0,
            retry_at_ms: None,
        }
    }

    pub fn on_disconnect(&mut self, now_ms: u64) -> u64 {
        if self.retry_at_ms.is_none() {
            self.attempt = self.attempt.saturating_add(1);
            let shift = self.attempt.saturating_sub(1).min(63);
            let factor = 1_u64.checked_shl(shift).unwrap_or(u64::MAX);
            let delay = self
                .policy
                .initial_delay_ms
                .saturating_mul(factor)
                .min(self.policy.max_delay_ms);
            self.retry_at_ms = Some(now_ms.saturating_add(delay));
        }
        self.retry_at_ms.unwrap_or(now_ms).saturating_sub(now_ms)
    }

    pub fn tick(&mut self, now_ms: u64) -> Option<ReconnectAction> {
        match self.retry_at_ms {
            Some(retry_at) if now_ms >= retry_at => {
                self.retry_at_ms = None;
                Some(ReconnectAction::Connect)
            }
            Some(retry_at) => Some(ReconnectAction::Wait(retry_at.saturating_sub(now_ms))),
            None => None,
        }
    }

    pub fn on_connected(&mut self) {
        self.attempt = 0;
        self.retry_at_ms = None;
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_is_capped_and_driven_by_caller_time() {
        let mut state = ReconnectState::new(ReconnectPolicy::new(100, 250));
        assert_eq!(state.on_disconnect(1_000), 100);
        assert_eq!(state.tick(1_050), Some(ReconnectAction::Wait(50)));
        assert_eq!(state.tick(1_100), Some(ReconnectAction::Connect));
        assert_eq!(state.on_disconnect(2_000), 200);
        assert_eq!(state.tick(2_200), Some(ReconnectAction::Connect));
        assert_eq!(state.on_disconnect(3_000), 250);
        state.on_connected();
        assert_eq!(state.attempt(), 0);
    }
}
