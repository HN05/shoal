use super::*;

#[test]
fn only_untracked_outputs_on_the_same_filesystem_can_move() {
    assert_eq!(
        ineligible("out", false, true),
        Some(Skip::Tracked("out".into()))
    );
    assert_eq!(
        ineligible("out", true, false),
        Some(Skip::Filesystem("out".into()))
    );
    assert_eq!(ineligible("out", true, true), None);
}

#[test]
fn changed_package_inputs_block_only_package_installations() {
    let outputs = ["web/node_modules".into()];
    for file in [
        "packages/lib/package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "bun.lock",
        "bun.lockb",
        ".npmrc",
        "patches/lib.patch",
        "prisma/schema.prisma",
        "app.js",
    ] {
        let changed = HashSet::from([file.to_owned()]);
        assert_eq!(
            dependency_change(&outputs, &changed),
            Some(Skip::DependencyInput(file.into()))
        );
        assert_eq!(dependency_change(&["target".into()], &changed), None);
    }
    assert_eq!(dependency_change(&outputs, &HashSet::new()), None);
    assert_eq!(
        dependency_change(
            &outputs,
            &HashSet::from(["web/node_modules/lib/index.js".into()])
        ),
        None
    );
}
