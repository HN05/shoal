use super::*;

#[test]
fn removal_matches_the_whole_string_and_repeated_additions_collapse() {
    let mut labels = Labels::from(["gpu".into(), "gpu=amd".into()]);
    let change = Change {
        add: Labels::from(["gpu=nvidia".into()]),
        remove: Labels::from(["gpu".into()]),
    };
    change.apply(&mut labels);
    change.apply(&mut labels);
    assert_eq!(
        labels,
        Labels::from(["gpu=nvidia".into(), "gpu=amd".into()])
    );
}

#[test]
fn owners_protect_their_states_on_addition_and_removal() {
    for (owner, label) in [
        (Owner::Space, "idle"),
        (Owner::Worktree, "dirty"),
        (Owner::Repository, "shared"),
        (Owner::Machine, "arm64"),
        (Owner::Machine, "offline"),
    ] {
        let mut change = Change {
            add: Labels::from([label.into()]),
            ..Default::default()
        };
        change.check(Owner::Profile).unwrap();
        change.check(owner).unwrap_err();
        std::mem::swap(&mut change.add, &mut change.remove);
        change.check(owner).unwrap_err();
    }
}

#[test]
fn counts_include_each_visible_owner_once_until_the_last_use_disappears() {
    let mut space = Group::new("s1", Owner::Space, Sources::default());
    space.labels.insert("gpu=amd", Source::Record);
    assert!(space.matches("gpu=amd:-gpu"));
    let mut repo = Group::new("r1", Owner::Repository, Sources::default());
    for layer in [ConfigLayer::LocalConfig, ConfigLayer::SharedRepository] {
        repo.labels.insert("gpu=amd", Source::Config(layer));
    }
    let mut report = Report {
        entities: vec![space.clone(), space, repo],
        ..Default::default()
    };
    report.aggregate();
    assert_eq!(
        report.counts["gpu=amd"],
        BTreeMap::from([(Owner::Space, 1), (Owner::Repository, 1)])
    );
    report.aggregate();
    assert!(!report.counts.contains_key("gpu=amd"), "{report:?}");
}

#[test]
fn forge_labels_cannot_satisfy_reserved_state_filters() {
    for (kind, selector, state, collision) in [
        (Owner::Issue, "r1/i1", "open", "closed"),
        (Owner::Pr, "r1/pr2", "failing", "passing"),
    ] {
        let mut item = Group::new(selector, kind, Sources::default());
        item.state(state);
        item.labels.insert(collision, Source::Forge);
        item.labels.insert("ios", Source::Forge);
        assert!(!item.matches(collision), "{item:?}");
        assert!(
            item.matches(&format!("ios:{state}:-{collision}")),
            "{item:?}"
        );
        item.state(collision);
        assert!(item.matches(collision), "{item:?}");
    }
}
