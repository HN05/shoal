use super::*;
use crate::config::{
    Config, Effective,
    repo::{ConfigLayers, parse},
};
use crate::model::ModeSpace;

/// The settings of a repository whose local config is `repository`, under
/// the global config `global`.
fn settings(global: &str, repository: &str) -> Effective {
    let layers = ConfigLayers {
        local_config: parse(repository).unwrap(),
        ..Default::default()
    };
    Config::from_toml(global).unwrap().resolve(&layers).unwrap()
}

fn mode(name: &crate::config::modes::ModeName) -> Option<SpaceMode<'_>> {
    Some(SpaceMode {
        name,
        space: ModeSpace {
            worktree: false,
            repository: true,
        },
    })
}

#[test]
fn a_mode_permission_in_any_layer_wins_over_permissions_in_any_layer() {
    // The global config's mode beats the repository's [permissions].
    let settings = settings(
        "[modes.chat.permissions]\nmerge = 'propose'\n",
        "[permissions]\nmerge = 'direct'\npush = 'propose'\n",
    );
    let chat = resolve(&settings, mode(&"chat".into())).unwrap();
    assert_eq!(chat.merge.value, Opening::Propose);
    // A key the mode leaves to [permissions] comes from it.
    assert_eq!(chat.push.value, Pushes::Propose);
}

#[test]
fn permissions_win_over_a_built_in_mode_default() {
    let settings = settings("", "[permissions]\nmerge = 'propose'\n");
    let master = resolve(&settings, mode(&"orchestrate".into())).unwrap();
    assert_eq!(master.merge.value, Opening::Propose);
    let settings = self::settings("", "");
    let master = resolve(&settings, mode(&"orchestrate".into())).unwrap();
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    assert!(master.merge.value > worker.merge.value);
}

#[test]
fn a_mode_of_the_user_and_a_space_without_one_have_the_key_defaults() {
    let settings = settings("[modes.triage]\nworktree = false\n", "");
    let triage = resolve(&settings, mode(&"triage".into())).unwrap();
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    assert_eq!(triage, worker);
    assert_eq!(resolve(&settings, None).unwrap(), worker);
}

#[test]
fn a_setup_mode_has_the_permissions_of_its_base() {
    let settings = settings("[modes.orchestrate.permissions]\npush = 'deny'\n", "");
    let global = SpaceMode {
        name: &modes::ModeName::SETUP,
        space: ModeSpace {
            worktree: false,
            repository: false,
        },
    };
    let orchestrate = SpaceMode {
        name: &modes::ModeName::ORCHESTRATE,
        ..global
    };
    assert_eq!(
        resolve(&settings, Some(global)).unwrap(),
        resolve(&settings, Some(orchestrate)).unwrap()
    );
}

#[test]
fn the_root_mode_holds_every_key_at_direct_whatever_permissions_say() {
    let settings = settings(
        "[permissions]\ndaemon = 'deny'\n",
        "[permissions]\npush = 'deny'\n",
    );
    let root = resolve(&settings, mode(&modes::ModeName::ROOT)).unwrap();
    assert_eq!(root.values(), PermissionsConfig::ROOT);
}

#[test]
fn a_mode_no_toml_layer_defines_has_permissions_and_the_key_defaults() {
    // Such as one only a Markdown file beside the global config names.
    let settings = settings("", "[permissions]\npush = 'propose'\n");
    let undefined = resolve(&settings, mode(&"markdown-only".into())).unwrap();
    assert_eq!(undefined, resolve(&settings, None).unwrap());
    assert_eq!(undefined.push.value, Pushes::Propose);
}

#[test]
fn a_space_below_another_takes_the_narrower_permission_from_its_parent() {
    let settings = settings("", "");
    let master = resolve(&settings, mode(&"orchestrate".into())).unwrap();
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    let below = master.below(&worker);
    assert_eq!(below.merge.value, worker.merge.value);
    assert_eq!(below.merge.from, PermissionSource::Parent);
    // Where the parent allows as much, the space's own mode decides.
    assert_eq!(below.push, master.push);
    assert_eq!(below.push.from, PermissionSource::Mode);
    // A parent that allows more widens nothing.
    assert_eq!(worker.below(&master), worker);
}

#[test]
fn only_direct_permissions_are_held_for_a_decision() {
    let settings = settings("", "");
    let master = resolve(&settings, mode(&"orchestrate".into())).unwrap();
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    use PermissionKey::{ApiWrites, Merge, Push};
    assert!(master.withheld(&[Merge, Push]).is_none());
    assert!(worker.withheld(&[Push]).is_none());
    assert!(worker.withheld(&[Merge, Push]).is_some());
    assert!(worker.withheld(&[ApiWrites]).is_some());
}

#[test]
fn a_narrowing_takes_known_keys_and_values_and_round_trips() {
    let assignments = ["push=deny".to_owned(), "merge = propose".to_owned()];
    let narrowing = PermissionsConfig::assigned(&assignments).unwrap();
    assert_eq!(narrowing.push, Some(Pushes::Deny));
    assert_eq!(narrowing.merge, Some(Opening::Propose));
    assert_eq!(
        PermissionsConfig::assigned(&narrowing.assignments()).unwrap(),
        narrowing
    );
    // A later assignment of a key replaces an earlier one.
    let again = ["push=deny".to_owned(), "push=propose".to_owned()];
    let replaced = PermissionsConfig::assigned(&again).unwrap();
    assert_eq!(replaced.push, Some(Pushes::Propose));
    for refused in ["push", "pushes=deny", "push=never", "issue_open=never"] {
        assert!(PermissionsConfig::assigned(&[refused.to_owned()]).is_err());
    }
}

#[test]
fn a_given_permission_applies_as_given_and_only_from_one_who_holds_it() {
    let settings = settings("", "");
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    let master = resolve(&settings, mode(&"orchestrate".into())).unwrap();
    let wider = PermissionsConfig::assigned(&["merge=direct".to_owned()]).unwrap();
    // A wider value than the mode's applies, even below a narrower parent.
    let given = worker.below(&worker).given(&wider);
    assert_eq!(given.merge.value, Opening::Direct);
    assert_eq!(given.merge.from, PermissionSource::Given);
    assert_eq!(given.push, worker.push);
    let narrower = PermissionsConfig::assigned(&["push=propose".to_owned()]).unwrap();
    assert_eq!(master.given(&narrower).push.value, Pushes::Propose);
    // Only one that holds a value gives it.
    assert!(wider.ensure_held(&worker).is_err());
    assert!(wider.ensure_held(&master).is_ok());
    assert!(narrower.ensure_held(&worker).is_ok());
}

#[test]
fn gate_narrows_between_direct_and_propose() {
    let settings = settings("", "[permissions]\npush = 'gate'\nmerge = 'gate'\n");
    let gated = resolve(&settings, None).unwrap();
    let proposing = resolve(&settings, None)
        .unwrap()
        .given(&PermissionsConfig::assigned(&["push=propose".to_owned()]).unwrap());
    let direct = resolve(&settings, None).unwrap().given(
        &PermissionsConfig::assigned(&["push=direct".to_owned(), "merge=direct".to_owned()])
            .unwrap(),
    );
    assert_eq!(gated.below(&direct).push.value, Pushes::Gate);
    assert_eq!(direct.below(&gated).merge.value, Opening::Gate);
    assert_eq!(gated.below(&proposing).push.value, Pushes::Propose);
    // A space holding `gate` gives it, but not `direct`; one holding
    // `propose` gives neither.
    let gate = PermissionsConfig::assigned(&["push=gate".to_owned()]).unwrap();
    assert!(gate.ensure_held(&gated).is_ok());
    assert!(gate.ensure_held(&proposing).is_err());
    let wider = PermissionsConfig::assigned(&["push=direct".to_owned()]).unwrap();
    assert!(wider.ensure_held(&gated).is_err());
    // The gate decides only where the narrowest governing key is `gate`.
    use PermissionKey::{Merge, Push};
    assert!(gated.gated(&[Merge, Push]));
    assert!(!proposing.gated(&[Merge, Push]));
    assert!(gated.withheld(&[Push]).is_some());
}

#[test]
fn no_built_in_mode_gates_a_key() {
    let settings = settings("", "");
    for name in crate::config::modes::built_in_modes().keys() {
        let permissions = resolve(&settings, mode(&name.as_str().into())).unwrap();
        assert!(
            (permissions.entries()).all(|(_, value, _)| value != Opening::Gate.as_str()),
            "{name}"
        );
    }
}

#[test]
fn a_dropped_key_gives_the_value_it_falls_back_to() {
    let settings = settings("", "");
    let master = resolve(&settings, mode(&"orchestrate".into())).unwrap();
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    let drop_merge = PermissionChange::assigned("merge=mode").unwrap();
    // A master session merges directly, which a worker does not hold.
    let refused = drop_merge.ensure_held(&master, &worker).unwrap_err();
    assert!(
        format!("{refused:#}").contains("merge=mode would give merge=direct"),
        "{refused:#}"
    );
    assert!(drop_merge.ensure_held(&worker, &worker).is_ok());
    assert!(drop_merge.ensure_held(&master, &master).is_ok());
    let set_merge = PermissionChange::assigned("merge=direct").unwrap();
    assert!(set_merge.ensure_held(&worker, &worker).is_err());
    // A registration or restore without a recorded key drops it.
    let recorded =
        PermissionsConfig::assigned(&["merge=propose".to_owned(), "push=deny".to_owned()]).unwrap();
    let given = PermissionsConfig::assigned(&["push=deny".to_owned()]).unwrap();
    assert_eq!(PermissionChange::between(&recorded, &given), drop_merge);
    let between = PermissionChange::between(&given, &recorded);
    assert_eq!(
        (between.set.merge, between.dropped),
        (Some(Opening::Propose), Vec::new())
    );
    assert_eq!(
        PermissionChange::between(&recorded, &recorded),
        PermissionChange::default()
    );
}

#[test]
fn a_permission_change_keeps_the_keys_it_does_not_name() {
    let given =
        PermissionsConfig::assigned(&["push=propose".to_owned(), "merge=propose".to_owned()])
            .unwrap();
    let change = |assignments: &[&str]| {
        let changes: Vec<_> = (assignments.iter())
            .map(|assignment| PermissionChange::assigned(assignment).unwrap())
            .collect();
        PermissionChange::combined(&changes)
    };
    let widened = change(&["push=direct"]).applied_to(given);
    assert_eq!(
        (widened.push, widened.merge),
        (Some(Pushes::Direct), Some(Opening::Propose))
    );
    let dropped = change(&["merge=mode"]).applied_to(given);
    assert_eq!((dropped.push, dropped.merge), (Some(Pushes::Propose), None));
    // A later assignment of a key replaces an earlier one, either way.
    assert_eq!(
        change(&["merge=mode", "merge=direct"])
            .applied_to(given)
            .merge,
        Some(Opening::Direct)
    );
    assert_eq!(
        change(&["merge=direct", "merge=mode"])
            .applied_to(given)
            .merge,
        None
    );
    for refused in ["pushes=mode", "push=never"] {
        assert!(PermissionChange::assigned(refused).is_err());
    }
}

#[test]
fn a_narrowings_changes_and_a_changes_assignments_give_it_again() {
    let narrowing =
        PermissionsConfig::assigned(&["push=deny".to_owned(), "merge=propose".to_owned()]).unwrap();
    let changes = narrowing.changes();
    assert_eq!(changes.len(), 2);
    assert_eq!(PermissionChange::combined(&changes).set, narrowing);
    let reassigned: Vec<_> = (changes.iter())
        .flat_map(PermissionChange::assignments)
        .map(|assignment| PermissionChange::assigned(&assignment).unwrap())
        .collect();
    assert_eq!(reassigned, changes);
    let dropped = PermissionChange::assigned("merge=mode").unwrap();
    assert_eq!(dropped.assignments(), ["merge=mode"]);
}

#[test]
fn only_a_dropped_key_held_below_its_widest_needs_the_fallback() {
    let settings = settings("", "");
    let root = resolve(&settings, mode(&modes::ModeName::ROOT)).unwrap();
    let worker = resolve(&settings, mode(&"worker".into())).unwrap();
    let drop_merge = PermissionChange::assigned("merge=mode").unwrap();
    assert!(!drop_merge.needs_fallback(&root));
    assert!(drop_merge.needs_fallback(&worker));
    let set_merge = PermissionChange::assigned("merge=direct").unwrap();
    assert!(!set_merge.needs_fallback(&worker));
}
