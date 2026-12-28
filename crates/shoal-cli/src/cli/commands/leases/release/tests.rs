use super::*;

fn port(name: &str) -> Held {
    Held::Port { name: name.into() }
}

fn permit(pool: &str, name: &str) -> Held {
    Held::Resource {
        pool: pool.into(),
        name: name.into(),
    }
}

fn named(path: &str) -> Named {
    match LeaseArg::parse(path).unwrap() {
        LeaseArg::Leases(path) => path.named,
        LeaseArg::Thread(thread) => panic!("{thread:?}"),
    }
}

#[test]
fn a_path_selects_each_lease_it_names_once() {
    let held = || {
        vec![
            Held::Containers,
            port("web"),
            permit("devices", "tests"),
            permit("devices", "lint"),
            permit("web", "tests"),
            // Reserved and requested anew.
            port("web"),
        ]
    };
    let selected = |path: &str| matching(held(), &named(path));
    assert_eq!(selected("ports/web"), [port("web")]);
    assert_eq!(
        selected("resources/devices"),
        [permit("devices", "tests"), permit("devices", "lint")]
    );
    assert_eq!(selected("leases").len(), 5);
    assert!(selected("ports/api").is_empty());
    assert!(selected("repos/devices").is_empty());
}

#[test]
fn several_are_listed_by_the_paths_that_release_them() {
    let selected = [port("web"), permit("devices", "tests"), Held::Containers];
    assert_eq!(
        listing(&Named::Every, &selected),
        "leases names 3 leases and requests:\n  ports/web\n  resources/devices/tests\n  containers\n"
    );
    for held in selected {
        assert!(matching(vec![held.clone()], &named(&held.to_string())) == [held]);
    }
}

#[test]
fn a_lease_released_meanwhile_is_no_failure() {
    let failed = |held: Held| (held, anyhow::anyhow!("unknown lease"));
    let (kept, gone) = settle(
        vec![failed(port("web")), failed(permit("devices", "tests"))],
        &[permit("devices", "tests"), port("late")],
    );
    let kept: Vec<Held> = kept.into_iter().map(|(held, _)| held).collect();
    assert_eq!(kept, [permit("devices", "tests")]);
    assert_eq!(gone, [port("web")]);
}

#[test]
fn ports_stay_with_containers_that_did_not_stop() {
    let failed = |held: Held| [(held, anyhow::anyhow!("compose stop failed"))];
    assert!(may_be_bound(&port("db"), &failed(Held::Containers)));
    assert!(!may_be_bound(&port("db"), &failed(port("web"))));
    let permit = permit("devices", "tests");
    assert!(!may_be_bound(&permit, &failed(Held::Containers)));
}
