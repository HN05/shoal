use std::time::Duration;

/// A run that uses less CPU than one clock tick a second uses none: the
/// kernel counts CPU time in ticks of a hundredth of a second.
const IDLE_MILLICORES: u32 = 10;

pub fn idle(millicores: u32) -> bool {
    millicores < IDLE_MILLICORES
}

/// The longest a run went without using the CPU, `millicores` of it in each
/// `step`. A step that nothing read shows no idling.
pub fn longest_idle(step: Duration, millicores: impl IntoIterator<Item = Option<u32>>) -> Duration {
    let mut longest = Duration::ZERO;
    let mut current = Duration::ZERO;
    for used in millicores {
        current = match used.is_some_and(idle) {
            true => current + step,
            false => Duration::ZERO,
        };
        longest = longest.max(current);
    }
    longest
}

/// Whether a run idle for `idle_for` waits for something other work holds:
/// longer than Shoal takes to respond, and than its earlier runs idled.
pub fn stalled(idle_for: Duration, response: Duration, earlier: Option<Duration>) -> bool {
    idle_for > response.max(earlier.unwrap_or_default())
}
