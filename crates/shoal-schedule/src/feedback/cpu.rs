use std::time::Duration;

/// The thousandths of a core runs used on average within `response` from
/// their start, none where none recorded it. Each run is its `step` and what
/// it used in each, none where nothing read it.
pub fn from_start<R>(
    response: Duration,
    runs: impl IntoIterator<Item = (Duration, R)>,
) -> Option<u64>
where
    R: IntoIterator<Item = Option<u64>>,
{
    let averages = runs.into_iter().filter_map(|(step, used)| {
        let steps = response.as_nanos().div_ceil(step.as_nanos().max(1));
        let steps = usize::try_from(steps).unwrap_or(usize::MAX);
        average(used.into_iter().take(steps.max(1)).flatten())
    });
    average(averages)
}

fn average(of: impl IntoIterator<Item = u64>) -> Option<u64> {
    let (sum, count) = (of.into_iter()).fold((0u64, 0u64), |(sum, count), one| {
        (sum.saturating_add(one), count + 1)
    });
    sum.checked_div(count)
}
