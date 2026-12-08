use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct Clock(Arc<Mutex<State>>);
#[derive(Default)]
struct State {
    paused: Option<Instant>,
    excluded: Duration,
}
impl Clock {
    pub(crate) fn shares_source(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn now(&self) -> Instant {
        let state = self.0.lock().expect("game clock poisoned");
        state.paused.unwrap_or_else(Instant::now) - state.excluded
    }
    /// Moves a paused clock forward, so a test can drive game time without the wall clock.
    #[cfg(test)]
    pub(crate) fn advance(&self, by: Duration) {
        let mut state = self.0.lock().expect("game clock poisoned");
        let at = state.paused.expect("only a paused clock is advanced");
        state.paused = Some(at + by);
    }
    pub fn paused(&self) -> bool {
        self.0.lock().expect("game clock poisoned").paused.is_some()
    }
    pub fn set_paused(&self, paused: bool) {
        let mut state = self.0.lock().expect("game clock poisoned");
        match (paused, state.paused) {
            (true, None) => state.paused = Some(Instant::now()),
            (false, Some(at)) => {
                state.excluded += at.elapsed();
                state.paused = None;
            }
            _ => {}
        }
    }
}
