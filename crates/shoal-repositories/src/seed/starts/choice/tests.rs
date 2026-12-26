use std::collections::HashSet;

use shoal_core::presets::Preset;

use super::{Fit, best};
use crate::seed::build::Build;

fn changed(files: &[&str]) -> HashSet<String> {
    files.iter().map(|file| (*file).to_owned()).collect()
}

#[test]
fn a_snapshot_fits_by_whether_its_commit_changed_build_inputs() {
    let cargo = Build::Preset(Preset::Cargo);
    let script = Build::Command(vec!["seed.sh".into()]);
    let lockfile = changed(&["Cargo.lock", "src/lib.rs"]);
    assert_eq!(Fit::of(&cargo, &lockfile), Fit::OtherInputs { changed: 2 });
    assert_eq!(
        Fit::of(&cargo, &changed(&["src/lib.rs"])),
        Fit::SameInputs { changed: 1 }
    );
    // A command of the repository's own names no build inputs.
    assert_eq!(Fit::of(&script, &lockfile), Fit::SameInputs { changed: 2 });
}

#[test]
fn the_best_snapshot_shares_build_inputs_then_changes_least_then_is_newest() {
    let cases = [
        (
            vec![
                Fit::OtherInputs { changed: 1 },
                Fit::SameInputs { changed: 40 },
            ],
            Some((1, Fit::SameInputs { changed: 40 })),
        ),
        (
            vec![
                Fit::SameInputs { changed: 9 },
                Fit::SameInputs { changed: 3 },
                Fit::SameInputs { changed: 3 },
            ],
            Some((1, Fit::SameInputs { changed: 3 })),
        ),
        (
            vec![Fit::OtherInputs { changed: 500 }],
            Some((0, Fit::OtherInputs { changed: 500 })),
        ),
        (vec![], None),
    ];
    for (fits, expected) in cases {
        assert_eq!(best(&fits), expected, "{fits:?}");
    }
}
