use super::*;

fn path(text: &str) -> LeasePath {
    match LeaseArg::parse(text).unwrap() {
        LeaseArg::Leases(path) => path,
        LeaseArg::Thread(thread) => panic!("{thread:?}"),
    }
}

fn named(text: &str) -> Named {
    path(text).named
}

fn refused(text: &str) -> String {
    LeaseArg::parse(text).unwrap_err().to_string()
}

#[test]
fn a_path_without_a_space_leaves_the_space_to_the_command() {
    assert_eq!(path("ports/web").space, None);
    let space = path("s12/ports/web").space;
    assert_eq!(space, Some(SpaceArg::parse("s12").unwrap()));
    assert_eq!(named("s12/ports/web"), named("ports/web"));
}

#[test]
fn a_thread_is_held_by_its_selector() {
    let thread = LeaseArg::parse("s3/t2").unwrap();
    assert!(matches!(thread, LeaseArg::Thread(_)), "{thread:?}");
}

#[test]
fn what_is_no_lease_is_refused() {
    for text in ["s12", "s12/name", "s12/progress", "s12/files/a.md"] {
        assert!(refused(text).contains("names no lease"), "{text}");
    }
    let value = refused("s12/ports/web/number");
    assert!(value.ends_with("name the lease ports/web"), "{value}");
    let several = refused("ports/web,api");
    assert!(several.contains("several paths"), "{several}");
}

#[test]
fn a_pool_takes_its_lease_name_from_the_path_or_the_option() {
    let option = named("resources/devices").with_name(Some("tests")).unwrap();
    assert_eq!(option, named("resources/devices/tests"));
    let wanted = option.wanted(&[AcquireOption::Member]).unwrap();
    let expected = Wanted::Resource {
        pool: Some("devices".into()),
        name: "tests".into(),
    };
    assert_eq!(wanted, expected);
    for text in ["resources/devices/tests", "resources", "ports", "ports/web"] {
        let both = named(text).with_name(Some("other"));
        assert!(both.is_err(), "{text}: {both:?}");
    }
}

#[test]
fn a_lease_left_unnamed_takes_the_default_name_where_its_kind_has_one() {
    let wanted = |text: &str| named(text).wanted(&[]);
    let sim = Wanted::Sim {
        name: "default".into(),
    };
    assert_eq!(wanted("sims").unwrap(), sim);
    let pool = Wanted::Resource {
        pool: Some("devices".into()),
        name: "default".into(),
    };
    assert_eq!(wanted("resources/devices").unwrap(), pool);
    assert_eq!(wanted("ports").unwrap(), Wanted::Port { name: None });
    for text in ["secrets", "leases"] {
        assert!(wanted(text).is_err(), "{text}");
    }
}

#[test]
fn an_option_of_another_kind_is_refused_by_name() {
    let refused = named("ports/web").wanted(&[AcquireOption::Port, AcquireOption::Clean]);
    let refused = refused.unwrap_err().to_string();
    assert_eq!(refused, "--clean does not fit ports");
    assert!(named("sims").wanted(&[AcquireOption::Clean]).is_ok());
}

#[test]
fn a_release_names_exactly_the_leases_its_path_does() {
    let held = [
        (LeaseKind::Ports, Some("web")),
        (LeaseKind::Containers, None),
        (LeaseKind::Resources, Some("devices/tests")),
        (LeaseKind::Resources, Some("devices/lint")),
        (LeaseKind::Resources, Some("tests/devices")),
    ];
    let matched = |text: &str| -> Vec<usize> {
        let named = named(text);
        (held.iter().enumerate())
            .filter(|(_, (kind, name))| named.names(*kind, *name))
            .map(|(index, _)| index)
            .collect()
    };
    assert_eq!(matched("leases"), [0, 1, 2, 3, 4]);
    assert_eq!(matched("ports/web"), [0]);
    assert_eq!(matched("containers"), [1]);
    assert_eq!(matched("resources/devices"), [2, 3]);
    assert_eq!(matched("resources/devices/tests"), [2]);
    assert_eq!(matched("resources/lint"), Vec::<usize>::new());
}

#[test]
fn a_kind_and_a_pool_name_a_set_of_leases() {
    for text in ["ports/web", "resources/devices/tests", "containers"] {
        assert!(named(text).is_one(), "{text}");
    }
    for text in ["leases", "sims", "resources", "resources/devices"] {
        assert!(!named(text).is_one(), "{text}");
    }
}

#[test]
fn a_space_is_named_once() {
    let given = || Some(SpaceArg::parse("s3").unwrap());
    assert_eq!(path("ports/web").space_or(given()).unwrap(), given());
    assert_eq!(path("s3/ports/web").space_or(None).unwrap(), given());
    let both = path("s12/ports/web").space_or(given()).unwrap_err();
    assert_eq!(
        both.to_string(),
        "the path names the space s12; drop --space s3"
    );
}
