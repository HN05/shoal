use super::*;

fn wait(cache: &'static str) -> Need<&'static str> {
    Need {
        cache,
        when_busy: WhenBusy::Wait,
    }
}

fn or_temporary(cache: &'static str) -> Need<&'static str> {
    Need {
        cache,
        when_busy: WhenBusy::Temporary,
    }
}

fn blocked(caches: &[&'static str]) -> Result<(), Blocked<&'static str>> {
    Err(Blocked(caches.to_vec()))
}

#[test]
fn the_first_waiting_work_takes_a_free_cache() {
    let decided = eligible(
        &HashSet::new(),
        &[vec![wait("release")], vec![wait("release")]],
    );
    assert_eq!(decided, [Ok(()), blocked(&["release"])]);
}

#[test]
fn work_behind_keeps_no_cache_from_work_that_waits_for_several() {
    let held = HashSet::from(["docs"]);
    let decided = eligible(
        &held,
        &[
            vec![wait("release"), wait("docs")],
            vec![wait("release")],
            vec![wait("other")],
            vec![],
        ],
    );
    let expected = [blocked(&["docs"]), blocked(&["release"]), Ok(()), Ok(())];
    assert_eq!(decided, expected);
}

#[test]
fn work_that_takes_a_temporary_directory_neither_waits_nor_makes_others_wait() {
    let held = HashSet::from(["release"]);
    let waiting = [
        vec![or_temporary("release"), or_temporary("docs")],
        vec![wait("docs")],
    ];
    assert_eq!(eligible(&held, &waiting), [Ok(()), Ok(())]);
}

#[test]
fn admitted_work_takes_every_cache_or_none() {
    let held = HashSet::from(["release"]);
    let granted = grant(&held, &[or_temporary("release"), wait("docs")]);
    assert_eq!(granted, Some(vec![Granted::Temporary, Granted::Held]));
    assert_eq!(grant(&held, &[wait("docs"), wait("release")]), None);
}
