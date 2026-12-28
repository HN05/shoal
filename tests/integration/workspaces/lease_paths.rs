use super::*;

const POOL: &str = "[resource_pools.devices]\ncapacity=2\n\
    [resource_pools.devices.resources.alpha]\n\
    [resource_pools.devices.resources.beta]\n";

/// A daemon with two workspaces that each hold a port `web`, the first of
/// them two leases of one pool, and the selector of each.
fn two_holders() -> (Fixture, String, String) {
    let fixture = Fixture::with_config(Some(POOL));
    for name in ["first", "second"] {
        fixture.add(name);
        fixture.ok(&["acquire", "ports/web", "--space", &fixture.id(name)]);
    }
    for (name, member) in [("tests", "alpha"), ("lint", "beta")] {
        let permit = ["acquire", "resources/devices", "--name", name];
        let space = fixture.id("first");
        fixture.ok(&[&permit[..], &["--member", member, "--space", &space]].concat());
    }
    let selector = |name: &str| format!("s{}", fixture.space(&fixture.id(name))["number"]);
    let (first, second) = (selector("first"), selector("second"));
    (fixture, first, second)
}

fn names(leases: &Value) -> Vec<&str> {
    let leases = leases.as_array().unwrap().iter();
    leases
        .map(|lease| lease["name"].as_str().unwrap())
        .collect()
}

#[test]
fn a_path_names_one_lease_of_one_space() {
    let (fixture, first, second) = two_holders();
    let port = |space: &str| {
        let views = fixture.ok(&["view", &format!("{space}/ports/web")]);
        shown_section(&views)["ports"][0]["port"].clone()
    };
    assert_ne!(port(&first), port(&second));

    let pool = fixture.ok(&["view", &format!("{first}/resources/devices")]);
    let mut held = names(&shown_section(&pool)["resources"])
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    held.sort();
    assert_eq!(held, ["lint", "tests"]);
    let one = fixture.ok(&["view", &format!("{first}/resources/devices/tests")]);
    let one = shown_section(&one);
    assert_eq!(names(&one["resources"]), ["tests"]);
    assert_eq!(one["resources"][0]["resource"], "alpha");

    let missing = fixture.run(&["view", &format!("{second}/resources/devices")]);
    assert!(!missing.status.success(), "{}", printed(&missing));
}

#[test]
fn a_listed_path_shows_the_lease_it_was_copied_from() {
    let (fixture, first, _) = two_holders();
    let listed = fixture.output(fixture.command().args(["--text", "view", "m/leases"]));
    let text = String::from_utf8(listed.stdout.clone()).unwrap();
    let paths: Vec<&str> = (text.lines())
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| word.starts_with(&format!("{first}/")))
        .collect();
    assert_eq!(paths.len(), 3, "{}", printed(&listed));
    for path in paths {
        let shown = fixture.output(fixture.command().args(["--text", "view", path]));
        assert!(shown.status.success(), "{}", printed(&shown));
        let shown = String::from_utf8(shown.stdout).unwrap();
        assert!(shown.contains(path), "{path}: {shown}");
    }
}

#[test]
fn a_path_without_a_space_is_the_current_spaces() {
    let (fixture, _, second) = two_holders();
    let own = scoped_command(&fixture, "second", &["view", "ports/web/number"]);
    assert!(own.status.success(), "{}", printed(&own));
    let named = fixture.ok(&["view", &format!("{second}/ports/web/number")]);
    let own: Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(own["views"], named["views"]);
}

#[test]
fn a_machine_refuses_the_value_of_a_lease_that_several_spaces_may_hold() {
    let (fixture, ..) = two_holders();
    let ports = shown_section(&fixture.ok(&["view", "m/ports/web"]));
    assert_eq!(ports["spaces"].as_array().unwrap().len(), 2, "{ports}");
    let value = fixture.run(&["view", "m/ports/web/number"]);
    assert!(!value.status.success(), "{}", printed(&value));
}

#[test]
fn a_reader_sees_what_a_space_holds_but_not_what_it_asks_for() {
    let guarded = "[ports.api]\nrequires_approval = true\napproval_lifetime = \"workspace\"\n";
    let fixture = Fixture::with_config(Some(guarded));
    for name in ["first", "second"] {
        fixture.add(name);
    }
    let asking = fixture.id("second");
    fixture.ok(&["acquire", "ports/web", "--space", &asking]);
    let reason = "demo for the board";
    let asked = ["acquire", "ports/api", "--reason", reason];
    let asked = scoped_command(&fixture, "second", &asked);
    assert_eq!(asked.status.code(), Some(2), "{}", printed(&asked));

    let space = format!("s{}", fixture.space(&asking)["number"]);
    for path in [
        format!("{space}/leases"),
        format!("{space}/ports"),
        "m/ports".to_owned(),
    ] {
        let shown_to = |name: &str| {
            let read = scoped_command(&fixture, name, &["view", &path]);
            assert!(read.status.success(), "{path}: {}", printed(&read));
            String::from_utf8(read.stdout).unwrap()
        };
        let (own, other) = (shown_to("second"), shown_to("first"));
        assert!(own.contains(reason), "{path}: {own}");
        assert!(other.contains("\"web\""), "{path}: {other}");
        assert!(!other.contains(reason), "{path}: {other}");
        assert!(!other.contains("\"api\""), "{path}: {other}");
    }
}

#[test]
fn a_catalog_path_offers_what_the_space_may_acquire_with_its_use() {
    let (fixture, first, second) = two_holders();
    let catalog = |path: &str| shown_section(&fixture.ok(&["view", path]));

    // The pool is global, so a space that holds none of it sees its use.
    let pool = &catalog(&format!("{second}/catalog/resources/devices"))["resources"][0];
    assert_eq!(pool["name"], "devices");
    assert_eq!(pool["usage"]["available"], 0, "{pool}");

    let old = fixture.ok(&["catalog", "port", "--workspace", &fixture.id("first")]);
    let ports = &catalog(&format!("{first}/catalog/ports"))["ports"];
    for field in ["start", "end", "on_conflict", "configured"] {
        assert_eq!(ports[field], old[field], "{field}");
    }

    let own = scoped_command(&fixture, "first", &["view", "catalog/resources"]);
    assert!(own.status.success(), "{}", printed(&own));
    let missing = fixture.run(&["view", &format!("{first}/catalog/resources/printers")]);
    let refusal = printed(&missing).to_string();
    assert!(!missing.status.success(), "{refusal}");
    assert!(refusal.contains("resources/devices"), "{refusal}");
}

#[test]
fn a_history_path_reads_the_requests_for_simulators() {
    let (fixture, first, _) = two_holders();
    for path in [format!("{first}/history/sims"), "m/history".to_owned()] {
        let history = shown_section(&fixture.ok(&["view", &path]));
        assert_eq!(history["requests"], serde_json::json!([]), "{path}");
    }
}

fn released(output: &Value) -> Vec<String> {
    let released = output["released"].as_array().unwrap().iter();
    let mut names: Vec<String> = released
        .map(|held| format!("{}/{}", held["kind"].as_str().unwrap(), held["name"]))
        .map(|held| held.replace('"', ""))
        .collect();
    names.sort();
    names
}

#[test]
fn a_listed_path_acquires_again_and_releases_the_lease_of_its_space_alone() {
    let (fixture, first, second) = two_holders();
    let path = format!("{first}/ports/web");
    let held = fixture.ok(&["acquire", &path]);
    let shown = shown_section(&fixture.ok(&["view", &path]))["ports"][0]["port"].clone();
    assert_eq!(held["port"], shown, "a repeated request returns the lease");

    assert_eq!(released(&fixture.ok(&["release", &path])), ["port/web"]);
    let again = fixture.run(&["release", &path]);
    assert!(!again.status.success(), "{}", printed(&again));
    let refusal = printed(&again).to_string();
    assert!(refusal.contains("ports/web"), "{refusal}");
    fixture.ok(&["view", &format!("{second}/ports/web")]);

    let twice = fixture.run(&["release", &path, "--space", &second]);
    assert!(!twice.status.success(), "{}", printed(&twice));
}

#[test]
fn a_pool_lists_the_leases_it_would_release_and_releases_those_once_confirmed() {
    let (fixture, first, _) = two_holders();
    let pool = format!("{first}/resources/devices");
    let refused = fixture.run(&["release", &pool]);
    let text = printed(&refused).to_string();
    assert!(!refused.status.success(), "{text}");
    for named in ["resources/devices/tests", "resources/devices/lint", "--yes"] {
        assert!(text.contains(named), "{named}: {text}");
    }
    assert!(!text.contains("ports/web"), "{text}");
    fixture.ok(&["view", &pool]);

    let one = fixture.ok(&["release", &format!("{pool}/tests")]);
    assert_eq!(released(&one), ["resource/tests"]);
    let rest = fixture.ok(&["release", &pool, "--yes"]);
    assert_eq!(released(&rest), ["resource/lint"]);
}

#[test]
fn a_path_to_a_space_the_caller_does_not_control_is_refused() {
    let (fixture, _, second) = two_holders();
    let path = format!("{second}/ports/web");
    for verb in ["acquire", "release"] {
        let refused = scoped_command(&fixture, "first", &[verb, &path]);
        assert!(!refused.status.success(), "{verb}: {}", printed(&refused));
    }
    fixture.ok(&["view", &path]);
    let own = scoped_command(&fixture, "first", &["release", "ports/web"]);
    assert!(own.status.success(), "{}", printed(&own));
    fixture.ok(&["view", &path]);
}

/// The permit's hook reserves a port while the release runs, after the
/// release has listed what it frees.
#[test]
fn a_lease_acquired_during_a_release_stays() {
    let fixture = Fixture::new();
    let hook = format!(
        "set -eu\n'{}' acquire ports/late --space \"$SHOAL_SPACE\"\n",
        support::shoal_binary()
    );
    install_hook_script(fixture.repo.join("reserve.sh"), &hook);
    commit_resource_config(
        &fixture.repo,
        "hooks.pre_resource_release = 'reserve.sh'\n[resources.signing]\n",
    );
    fixture.add("changing");
    let space = fixture.id("changing");
    for path in ["ports/web", "resources/signing"] {
        fixture.ok(&["acquire", path, "--space", &space]);
    }
    let all = fixture.ok(&["release", "--yes", "--space", &space]);
    assert_eq!(released(&all), ["port/web", "resource/default"]);
    let left = fixture.section(&space, "leases");
    assert_eq!(names(&left["ports"]), ["late"], "{left}");
}
