use super::*;
use crate::stand_in::Fixture;

const GIB: u64 = 1 << 30;

/// The poll interval the samples below come at, and the gap they allow.
const POLL: Duration = Duration::from_secs(10);
const GAP: Duration = Duration::from_secs(30);

fn at(seconds: u64) -> UnixTime {
    UnixTime::EPOCH + Duration::from_secs(seconds)
}

/// The origins `series` ends as it reads `outside(t)` every poll from 0
/// until `until`.
fn follow(series: &mut Series, until: Duration, outside: impl Fn(u64) -> u64) -> Vec<Origin> {
    let polls = until.as_secs() / POLL.as_secs();
    (0..=polls)
        .map(|poll| poll * POLL.as_secs())
        .flat_map(|seconds| series.observe(at(seconds), Some(outside(seconds)), GAP))
        .collect()
}

#[test]
fn an_origin_ends_after_its_horizon_with_the_most_read_since() {
    let mut series = Series::default();
    // Outside memory rises by a GiB for one sample ten minutes in.
    let spike = |seconds| match seconds {
        600 => 7 * GIB,
        _ => 6 * GIB,
    };
    let ended = follow(&mut series, HORIZON + EVERY, spike);
    let expected = [
        Origin {
            at: at(0),
            outside: 6 * GIB,
            highest: 7 * GIB,
        },
        Origin {
            at: at(EVERY.as_secs()),
            outside: 6 * GIB,
            highest: 7 * GIB,
        },
    ];
    assert_eq!(ended, expected);
}

#[test]
fn a_gap_or_a_missing_reading_drops_the_open_origins() {
    let mut series = Series::default();
    let ended = follow(&mut series, EVERY, |_| 6 * GIB);
    assert!(ended.is_empty());
    // A reading long after the last starts over from it.
    let late = EVERY + GAP + POLL;
    assert!(
        series
            .observe(at(late.as_secs()), Some(GIB), GAP)
            .is_empty()
    );
    let after = (late + HORIZON).as_secs();
    let ended = series.observe(at(after), Some(GIB), GAP);
    assert!(ended.is_empty(), "{ended:?}");
    // So does a missing reading.
    let mut series = Series::default();
    follow(&mut series, EVERY, |_| 6 * GIB);
    assert!(
        series
            .observe(at(EVERY.as_secs() + 10), None, GAP)
            .is_empty()
    );
    assert!(series.open.is_empty());
}

#[test]
fn a_steady_series_gives_a_smaller_margin_than_a_growing_one() {
    let day = Duration::from_secs(6 * 60 * 60);
    // A machine that only runs Shoal: outside memory wavers by a few MiB.
    let steady = |seconds: u64| 4 * GIB + (seconds % 7) * (1 << 20);
    // A machine the user works at: outside memory climbs by 3 GiB each
    // hour, as a browser fills, then falls back.
    let working = |seconds: u64| 4 * GIB + (seconds % 3600) * 3 * GIB / 3600;
    let steady = follow(&mut Series::default(), day, steady);
    let working = follow(&mut Series::default(), day, working);
    let steady = margin_of(steady.iter().map(Origin::growth));
    let working = margin_of(working.iter().map(Origin::growth));
    assert!(steady < 8 << 20, "{steady}");
    assert!(working >= GIB / 2, "{working}");
}

#[test]
fn too_few_origins_keep_no_margin() {
    let growths = std::iter::repeat_n(GIB, ENOUGH_ERRORS - 1);
    assert_eq!(margin_of(growths), 0);
    let growths = std::iter::repeat_n(GIB, ENOUGH_ERRORS);
    assert_eq!(margin_of(growths), GIB);
}

#[tokio::test]
async fn kept_origins_set_the_margin_until_they_expire() -> Result<(), anyhow::Error> {
    let fixture = Fixture::new().await;
    let store = &fixture.agents.store;
    let origins: Vec<Origin> = (0..ENOUGH_ERRORS as u64)
        .map(|index| Origin {
            at: at(index * EVERY.as_secs()),
            outside: 4 * GIB,
            highest: 6 * GIB,
        })
        .collect();
    let now = origins.last().map_or(UnixTime::EPOCH, |origin| origin.at);
    let ended = origins.clone();
    store
        .write(move |tx| {
            record(tx, &ended, now);
            Ok(())
        })
        .await?;
    assert_eq!(margin(&store.state(), now), 2 * GIB);
    // A day after the first, it no longer counts, and the next write
    // forgets it.
    let later = at(KEPT.as_secs());
    assert_eq!(margin(&store.state(), later), 0);
    store
        .write(move |tx| {
            record(tx, &[], later);
            Ok(())
        })
        .await?;
    let kept = store.state().all::<OriginKind>().count();
    assert_eq!(kept, ENOUGH_ERRORS - 1);
    Ok(())
}
