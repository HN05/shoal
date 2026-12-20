use crate::time::UnixTime;

/// The time the start driver decides by: the wall clock, or in a paused
/// test, a wall-clock time that moves only with Tokio's paused clock, so no
/// test depends on when the next second begins.
#[derive(Debug, Default)]
pub(crate) struct StartClock {
    #[cfg(test)]
    paused: std::sync::Mutex<Option<(UnixTime, tokio::time::Instant)>>,
}

impl StartClock {
    pub(crate) fn now(&self) -> UnixTime {
        #[cfg(test)]
        if let Some((at, since)) = *self.paused.lock().unwrap() {
            return at + since.elapsed();
        }
        UnixTime::now()
    }

    /// Call this inside a runtime whose clock is paused.
    #[cfg(test)]
    pub(crate) fn pause(&self) {
        let paused = (UnixTime::now(), tokio::time::Instant::now());
        *self.paused.lock().unwrap() = Some(paused);
    }
}
