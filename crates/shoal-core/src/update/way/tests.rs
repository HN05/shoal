use std::path::PathBuf;

use super::{Installation, Installed, Way, way};

#[test]
fn only_a_downloaded_release_build_with_auto_update_on_installs_on_its_own() {
    let downloaded = || Installed::Downloaded(Installation::Binary(PathBuf::from("/bin/shoal")));
    assert_eq!(
        way(true, false, downloaded()),
        Way::Install(Installation::Binary(PathBuf::from("/bin/shoal")))
    );
    assert!(matches!(
        way(false, false, downloaded()),
        Way::Manual { .. }
    ));
    assert!(matches!(way(true, true, downloaded()), Way::Manual { .. }));
    assert_eq!(way(true, false, Installed::Homebrew), Way::Homebrew);
}
