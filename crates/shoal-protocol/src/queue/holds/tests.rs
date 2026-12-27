use super::*;

#[test]
fn an_upstream_limit_names_its_model_and_upstream_when_it_knows_them() {
    let until = UnixTime::from_seconds(1_700_000_000);
    let limit = |model: Option<&str>, upstream: Option<&str>| HeldBy::UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until,
        model: model.map(str::to_owned),
        upstream: upstream.map(str::to_owned),
        reported_by: None,
        next_probe: None,
    };
    let at = until.local_minutes();
    assert_eq!(
        held_by_label(&limit(Some("glm-5.3"), Some("https://gateway"))),
        format!("upstream rate limited on glm-5.3 at https://gateway until {at}")
    );
    assert_eq!(
        held_by_label(&limit(Some("opus"), None)),
        format!("upstream rate limited on opus until {at}")
    );
}

#[test]
fn an_upstream_limit_names_the_machine_that_reported_it_and_its_next_probe() {
    let until = UnixTime::from_seconds(1_700_000_000);
    let next_probe = UnixTime::from_seconds(1_699_990_000);
    let limit = HeldBy::UpstreamLimit {
        limit: ServiceLimit::Exhausted,
        until,
        model: None,
        upstream: None,
        reported_by: Some("fedora".into()),
        next_probe: Some(next_probe),
    };
    assert_eq!(
        held_by_label(&limit),
        format!(
            "upstream out of quota until {}, reported by fedora, next probe at {}",
            until.local_minutes(),
            next_probe.local_minutes()
        )
    );
}

#[test]
fn a_busy_cache_names_what_holds_it() {
    let busy = |cache: &str, holder| BusyCache {
        cache: cache.into(),
        holder,
    };
    let caches = vec![
        busy(
            "release",
            CacheHolder::Space {
                number: Some(12.into()),
            },
        ),
        busy(
            "docs",
            CacheHolder::Warming {
                cache: "site".into(),
            },
        ),
    ];
    let label = held_by_label(&HeldBy::CachesBusy { caches });
    assert!(label.contains("cache release, which s12 uses"), "{label}");
    assert!(
        label.contains("cache docs, which the warming of site uses"),
        "{label}"
    );
}

#[test]
fn an_oom_backoff_names_its_kills_and_when_it_ends() {
    let until = UnixTime::from_seconds(1_700_000_000);
    let backoff = HeldBy::OomBackoff { kills: 3, until };
    let label = held_by_label(&backoff);
    assert!(
        label.contains("3 OOM kills") && label.ends_with(&until.local_minutes()),
        "{label}"
    );
}

#[test]
fn the_highest_ranked_build_waiting_for_memory_names_its_booking() {
    let at = UnixTime::from_seconds(1_700_000_000);
    let booked = |at| HeldBy::Booked {
        needed: 4 << 30,
        left: 1 << 30,
        whole_machine: false,
        at,
    };
    assert_eq!(
        held_by_label(&booked(Some(at))),
        format!(
            "memory: needs 4.0 GiB, 1.0 GiB left; booked for {}",
            at.local_minutes()
        )
    );
    assert!(
        held_by_label(&booked(None)).ends_with("booked once a build of unknown length ends"),
        "{}",
        held_by_label(&booked(None))
    );
}

#[test]
fn a_build_behind_a_booking_names_when_it_would_end() {
    let booked = UnixTime::from_seconds(1_700_000_000);
    let ends = UnixTime::from_seconds(1_700_000_600);
    let behind = |ends| HeldBy::BehindBooking {
        booked: Some(booked),
        ends,
    };
    let label = held_by_label(&behind(Some(ends)));
    assert!(
        label.contains(&format!("booked for {}", booked.local_minutes()))
            && label.contains(&format!("would end at {}", ends.local_minutes())),
        "{label}"
    );
    let unknown = held_by_label(&behind(None));
    assert!(unknown.contains("has no predicted length"), "{unknown}");
    let unbooked = HeldBy::BehindBooking {
        booked: None,
        ends: Some(ends),
    };
    let label = held_by_label(&unbooked);
    assert!(label.contains("unknown length"), "{label}");
}

#[test]
fn restore_holds_name_what_delays_the_update() {
    for (held, reason) in [
        (HeldBy::DiskRecovery, "cleanup threshold"),
        (HeldBy::ItemsClaimed, "linked items"),
        (HeldBy::NoWaitingWrapper, "no wrapper"),
    ] {
        let label = held_by_label(&held);
        assert!(label.contains(reason), "{label}");
    }
}
