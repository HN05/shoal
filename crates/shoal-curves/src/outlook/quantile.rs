//! Quantiles of weighed values.

/// The least of `values`, each with its weight, that `share` of the weight
/// reaches no higher than; none without weight.
pub(super) fn quantile(values: &mut [(f64, f64)], share: f64) -> Option<f64> {
    values.sort_unstable_by(|(one, _), (other, _)| one.total_cmp(other));
    let total: f64 = values.iter().map(|(_, weight)| weight).sum();
    if total <= 0.0 {
        return None;
    }
    let mut reached = 0.0;
    let found = values.iter().find(|(_, weight)| {
        reached += weight;
        reached >= share * total * (1.0 - f64::EPSILON * 8.0)
    });
    found.or(values.last()).map(|(value, _)| *value)
}
