use shoal_protocol::{
    caffeine::{Caffeine, CaffeineEnd, KeepAwakeState},
    keep_awake::KeepAwake,
};

use super::*;

#[test]
fn status_names_failing_cleanup() {
    let status = crate::protocol::DaemonStatus {
        pid: 42,
        version: "1.0.0".into(),
        uptime_secs: 1,
        managed: true,
        unread_notifications: 0,
        access_stalls: Vec::new(),
        disk: None,
        cleanup_error: Some("Automatic cleanup failed 2 consecutive passes".into()),
        hub: None,
        paused: None,
        keep_awake: KeepAwakeState {
            configured: KeepAwake::Off,
            caffeine: None,
        },
        work_memory: NO_LIMIT,
    };
    let message = status_message(&status);
    assert_eq!(
        message.lines().nth(1),
        Some("Automatic cleanup failed 2 consecutive passes"),
        "{message}"
    );
}

#[test]
fn status_names_why_the_link_to_the_hub_is_down() {
    let membership = shoal_protocol::hub::Membership {
        member: "m1".to_owned().into(),
        number: 2.into(),
        name: "laptop".into(),
        through: shoal_protocol::hub::Route::Command(vec!["ssh".into(), "desk".into()]),
        joined_at: crate::time::UnixTime::from_seconds(0),
    };
    let status = crate::protocol::DaemonStatus {
        pid: 42,
        version: "1.0.0".into(),
        uptime_secs: 1,
        managed: true,
        unread_notifications: 0,
        access_stalls: Vec::new(),
        disk: None,
        cleanup_error: None,
        hub: Some(shoal_protocol::hub::HubRole::Member {
            membership,
            route: shoal_protocol::hub::Route::Command(vec!["ssh".into(), "desk".into()]),
            connected: false,
            problem: Some("the hub revoked this machine's credential".into()),
            availability: None,
        }),
        paused: None,
        keep_awake: KeepAwakeState {
            configured: KeepAwake::Off,
            caffeine: None,
        },
        work_memory: NO_LIMIT,
    };
    let message = status_message(&status);
    let line = message.lines().nth(1).unwrap_or_default();
    assert!(line.contains("laptop (m1)"), "{message}");
    assert!(
        line.ends_with("the hub revoked this machine's credential"),
        "{message}"
    );
}

#[test]
fn status_says_since_when_the_machine_is_paused() {
    let since = crate::time::UnixTime::from_seconds(1_800_000_000);
    let status = crate::protocol::DaemonStatus {
        pid: 42,
        version: "1.0.0".into(),
        uptime_secs: 1,
        managed: true,
        unread_notifications: 0,
        access_stalls: Vec::new(),
        disk: None,
        cleanup_error: None,
        hub: None,
        paused: Some(since),
        keep_awake: KeepAwakeState {
            configured: KeepAwake::Off,
            caffeine: None,
        },
        work_memory: NO_LIMIT,
    };
    let message = status_message(&status);
    let line = message.lines().nth(1).unwrap_or_default();
    assert!(line.contains(&since.local_minutes()), "{message}");
}

#[test]
fn status_names_the_keep_awake_level_in_effect_and_what_sets_it() {
    let configured = KeepAwakeState {
        configured: KeepAwake::Finish,
        caffeine: None,
    };
    let line = keep_awake_line(&configured);
    assert!(line.contains("finish"), "{line}");
    assert!(line.contains("config"), "{line}");
    let until = crate::time::UnixTime::from_seconds(1_800_003_600);
    let caffeinated = KeepAwakeState {
        caffeine: Some(Caffeine {
            since: crate::time::UnixTime::from_seconds(1_800_000_000),
            level: KeepAwake::Always,
            ends: CaffeineEnd::At(until),
        }),
        ..configured
    };
    let line = keep_awake_line(&caffeinated);
    assert!(line.contains(": always until"), "{line}");
    assert!(line.contains(&until.local_minutes()), "{line}");
    assert!(line.contains("caffeinate"), "{line}");
}

const NO_LIMIT: WorkMemoryLimit = WorkMemoryLimit {
    bytes: None,
    percent: None,
    source: MemoryLimitSource::Load,
    slice: None,
};

#[test]
fn status_names_the_work_memory_limit_and_what_sets_it() {
    let line = |bytes, percent, source| {
        work_memory_line(&WorkMemoryLimit {
            bytes,
            percent,
            source,
            slice: None,
        })
    };
    let from_load = line(Some(24 << 30), Some(75), MemoryLimitSource::Load);
    assert!(
        from_load.ends_with("24.0 GiB, 75% of RAM, from load"),
        "{from_load}"
    );
    let written = line(Some(8 << 30), None, MemoryLimitSource::Config);
    assert!(written.ends_with("8.0 GiB, from memory_limit"), "{written}");
    let off = line(None, None, MemoryLimitSource::Config);
    assert!(off.ends_with("none, from memory_limit"), "{off}");
    let unenforced = line(None, None, MemoryLimitSource::Load);
    assert!(unenforced.ends_with("none"), "{unenforced}");
}

#[test]
fn an_exit_points_to_restoring_only_the_spaces_it_stopped() {
    let left = Left::Spaces(vec![2.into(), 5.into()]);
    let restore = left.restore().unwrap_or_default();
    assert!(restore.ends_with("shoal resume s2 s5"), "{restore}");
    assert_eq!(Left::Spaces(Vec::new()).restore(), None);
}

#[test]
fn status_names_a_slice_cap_that_differs_from_the_limit() {
    let limit = |slice| WorkMemoryLimit {
        bytes: Some(3 << 30),
        percent: Some(75),
        source: MemoryLimitSource::Load,
        slice,
    };
    let lower = work_memory_line(&limit(Some(SliceMemoryCap {
        bytes: Some(3 << 29),
    })));
    assert!(
        lower.ends_with("from load; the work slice throttles above 1.5 GiB"),
        "{lower}"
    );
    let uncapped = work_memory_line(&limit(Some(SliceMemoryCap { bytes: None })));
    assert!(
        uncapped.ends_with("the work slice has no cap"),
        "{uncapped}"
    );
}
