//! A run's curve as the matching reads it: in steps of the matching's own
//! length, over the time the run was active.
use std::{collections::BTreeMap, time::Duration};

use super::Earlier;
use crate::curve::{Curve, Step};

/// The programs of a step, a bit for each name of a [`Vocabulary`].
pub(super) type ProgramSet = u128;

/// The names that tell steps apart: those more than one run ran. A name
/// only one run knows, as one with a build's hash in it, says nothing of
/// what another run resembles.
#[derive(Debug, Clone, Default)]
pub(super) struct Vocabulary(BTreeMap<String, u32>);

impl Vocabulary {
    pub(super) fn shared_by<'a>(curves: impl Iterator<Item = &'a Curve>) -> Self {
        let mut runs: BTreeMap<&String, usize> = BTreeMap::new();
        for curve in curves {
            let mut names: Vec<&String> = (curve.steps().iter().flatten())
                .flat_map(|step| step.programs.keys())
                .collect();
            names.sort_unstable();
            names.dedup();
            for name in names {
                *runs.entry(name).or_default() += 1;
            }
        }
        let mut shared: Vec<(&String, usize)> =
            runs.into_iter().filter(|(_, runs)| *runs > 1).collect();
        shared.sort_by_key(|(_, runs)| std::cmp::Reverse(*runs));
        shared.truncate(ProgramSet::BITS as usize);
        let bits = (0..)
            .zip(shared)
            .map(|(bit, (name, _))| (name.clone(), bit));
        Self(bits.collect())
    }

    fn set(&self, step: &Step) -> ProgramSet {
        (step.programs.keys())
            .filter_map(|name| self.0.get(name))
            .fold(0, |set, bit| set | (1 << bit))
    }
}

/// What a run held and used in one step of the matching.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Point {
    /// In bytes. A step nothing read holds what the steps around it did.
    pub(super) memory: u64,
    /// Whether a reading found `memory`.
    pub(super) read: bool,
    pub(super) millicores: Option<u32>,
    pub(super) jobs: Option<u32>,
    pub(super) programs: ProgramSet,
}

/// A run in steps of equal length over its active time.
#[derive(Debug, Clone)]
pub(super) struct Track {
    pub(super) points: Vec<Point>,
    /// Whether the run ended on its own, rather than being cut short.
    pub(super) whole: bool,
    /// Its length in steps, which its last step may only partly fill.
    pub(super) length: f64,
}

impl Track {
    /// The track of an earlier run. One without a reading, as a run shorter
    /// than the first, held its peak throughout.
    pub(super) fn of(earlier: &Earlier<'_>, step: Duration, names: &Vocabulary) -> Self {
        let length = steps_in(earlier.active, step);
        let mut points = points(earlier.curve, earlier.paused, step, names);
        if points.is_empty() {
            let held = Point {
                memory: earlier.peak,
                read: true,
                millicores: None,
                jobs: None,
                programs: 0,
            };
            points = vec![held; (length.ceil() as usize).max(1)];
        }
        Self {
            length: length.clamp(points.len() as f64 - 1.0, points.len() as f64),
            points,
            whole: earlier.whole,
        }
    }
}

pub(super) fn steps_in(time: Duration, step: Duration) -> f64 {
    time.as_secs_f64() / step.as_secs_f64()
}

/// The steps of `curve` in steps of `length`, without the `paused` time.
pub(super) fn points(
    curve: &Curve,
    paused: Duration,
    length: Duration,
    names: &Vocabulary,
) -> Vec<Point> {
    let active = without_pauses(curve, paused);
    if active.iter().all(|step| step.is_none()) {
        return Vec::new();
    }
    let (from, to) = (curve.step().as_secs_f64(), length.as_secs_f64());
    let count = (active.len() as f64 * from / to).ceil() as usize;
    let merged = (0..count).map(|at| {
        let first = (at as f64 * to / from) as usize;
        let end = (((at + 1) as f64 * to / from).ceil() as usize).min(active.len());
        merged(active[first.min(end)..end].iter().flatten().copied(), names)
    });
    filled(merged.collect())
}

/// The steps of `curve` but for those `paused` left without a reading: the
/// longest unread stretches, up to that time. Any other unread step is a
/// reading missed while the run went on.
fn without_pauses(curve: &Curve, paused: Duration) -> Vec<Option<&Step>> {
    let steps: Vec<Option<&Step>> = curve.steps().iter().map(Option::as_ref).collect();
    if paused < curve.step() || curve.step().is_zero() {
        return steps;
    }
    let mut unread: Vec<std::ops::Range<usize>> = Vec::new();
    for (at, _) in steps.iter().enumerate().filter(|(_, step)| step.is_none()) {
        match unread.last_mut() {
            Some(stretch) if stretch.end == at => stretch.end = at + 1,
            _ => unread.push(at..at + 1),
        }
    }
    unread.sort_by_key(|stretch| std::cmp::Reverse(stretch.len()));
    let mut left = (paused.as_secs() / curve.step().as_secs()) as usize;
    let mut dropped = vec![false; steps.len()];
    for stretch in unread {
        let taken = stretch.len().min(left);
        dropped[stretch.start..stretch.start + taken].fill(true);
        left -= taken;
    }
    let kept = steps.into_iter().zip(dropped);
    kept.filter(|(_, dropped)| !dropped)
        .map(|(step, _)| step)
        .collect()
}

/// What `steps` show together: the most memory and jobs, the mean CPU and
/// every program; none without one.
fn merged<'a>(steps: impl Iterator<Item = &'a Step>, names: &Vocabulary) -> Option<Point> {
    let steps: Vec<&Step> = steps.collect();
    let cores: Vec<u64> = (steps.iter())
        .filter_map(|step| step.millicores.map(u64::from))
        .collect();
    let mean = cores.iter().sum::<u64>().checked_div(cores.len() as u64);
    Some(Point {
        memory: steps.iter().map(|step| step.memory).max()?,
        read: true,
        millicores: mean.map(|mean| u32::try_from(mean).unwrap_or(u32::MAX)),
        jobs: steps.iter().filter_map(|step| step.concurrency).max(),
        programs: steps.iter().fold(0, |set, step| set | names.set(step)),
    })
}

/// `points` with each one nothing read holding the higher memory of the
/// nearest read ones, and nothing said of the rest.
fn filled(points: Vec<Option<Point>>) -> Vec<Point> {
    let held = |point: &Option<Point>| point.map(|point| point.memory);
    let missed = |at: usize| {
        let before = points[..at].iter().rev().find_map(held);
        let after = points[at..].iter().find_map(held);
        Point {
            memory: before.max(after).unwrap_or(0),
            read: false,
            millicores: None,
            jobs: None,
            programs: 0,
        }
    };
    (points.iter().enumerate())
        .map(|(at, point)| point.unwrap_or_else(|| missed(at)))
        .collect()
}
