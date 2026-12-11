use std::collections::{BTreeMap, BTreeSet};

/// The programs running in a run's processes, by executable name alone,
/// with how many processes run each.
pub type Programs = BTreeMap<String, u32>;

/// The most programs a step keeps, so that a curve, which the wrapper sends
/// in one frame, stays small whatever its run starts.
pub const MAX_STEP_PROGRAMS: usize = 6;

/// The most bytes of a program's name a step keeps.
pub const MAX_PROGRAM_NAME: usize = 64;

/// The most programs a curve names.
pub const MAX_PROGRAMS: usize = 64;

/// The programs a step keeps of those a reading found, `found`: each name
/// cut to [`MAX_PROGRAM_NAME`] bytes, and of those the
/// [`MAX_STEP_PROGRAMS`] most numerous.
pub(crate) fn kept(found: Programs) -> Programs {
    let mut cut = Programs::new();
    for (name, count) in found {
        add_most(&mut cut, shortened(name), count);
    }
    most_numerous(cut, MAX_STEP_PROGRAMS)
}

/// What a step keeps of the programs two steps kept, `earlier` and
/// `later`: the most of each program, and of those the
/// [`MAX_STEP_PROGRAMS`] most numerous.
pub(crate) fn merged(mut earlier: Programs, later: Programs) -> Programs {
    for (name, count) in later {
        add_most(&mut earlier, name, count);
    }
    most_numerous(earlier, MAX_STEP_PROGRAMS)
}

/// The programs a curve names, of the programs its steps keep, `steps`:
/// the [`MAX_PROGRAMS`] with the most processes in a step.
pub(crate) fn named<'a>(steps: impl Iterator<Item = &'a Programs>) -> BTreeSet<String> {
    let mut most = Programs::new();
    for programs in steps {
        for (name, count) in programs {
            add_most(&mut most, name.clone(), *count);
        }
    }
    most_numerous(most, MAX_PROGRAMS).into_keys().collect()
}

/// Raise the count of `name` in `programs` to at least `count`.
fn add_most(programs: &mut Programs, name: String, count: u32) {
    let most = programs.entry(name).or_default();
    *most = (*most).max(count);
}

/// The `limit` programs of `programs` with the most processes, the first by
/// name among equals.
fn most_numerous(programs: Programs, limit: usize) -> Programs {
    if programs.len() <= limit {
        return programs;
    }
    let mut ranked: Vec<_> = programs.into_iter().collect();
    ranked.sort_by(|(name, count), (other, other_count)| {
        other_count.cmp(count).then_with(|| name.cmp(other))
    });
    ranked.truncate(limit);
    ranked.into_iter().collect()
}

/// `name` cut to at most [`MAX_PROGRAM_NAME`] bytes, at a character's
/// boundary.
fn shortened(mut name: String) -> String {
    let mut end = name.len().min(MAX_PROGRAM_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    name
}

#[cfg(test)]
mod tests;
