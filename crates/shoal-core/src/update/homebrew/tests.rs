use std::{fs, path::Path};

use anyhow::Result;

use super::{Homebrew, offered_version};
use crate::test_support::install_test_script;

#[test]
fn a_keg_names_the_prefix_whose_brew_upgrades_it() {
    let prefix = |binary: &str| Homebrew::of(Path::new(binary)).map(|homebrew| homebrew.prefix);
    assert_eq!(
        prefix("/opt/homebrew/Cellar/shoal/0.9.5/libexec/shoal"),
        Some("/opt/homebrew".into())
    );
    assert_eq!(
        prefix("/home/linuxbrew/.linuxbrew/Cellar/shoal/0.9.5/bin/shoal"),
        Some("/home/linuxbrew/.linuxbrew".into())
    );
    assert_eq!(prefix("/Users/me/.local/bin/shoal"), None);
}

#[test]
fn the_offered_version_is_the_formulas_stable_one() -> Result<()> {
    let info =
        br#"{"formulae":[{"name":"shoal","versions":{"stable":"0.22.2","head":null}}],"casks":[]}"#;
    assert_eq!(offered_version(info)?, "0.22.2");
    assert!(offered_version(br#"{"formulae":[],"casks":[]}"#).is_err());
    Ok(())
}

#[tokio::test]
async fn homebrew_fetches_its_taps_before_it_reads_and_upgrades_the_formula() -> Result<()> {
    let prefix = tempfile::tempdir()?;
    let calls = prefix.path().join("calls");
    install_test_script(
        prefix.path().join("bin/brew"),
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\n[ \"$1\" = info ] && echo '{{\"formulae\":[{{\"versions\":{{\"stable\":\"0.30.0\"}}}}]}}'\nexit 0\n",
            calls.display()
        ),
    );
    let homebrew = Homebrew {
        prefix: prefix.path().to_owned(),
    };
    assert_eq!(homebrew.offered().await?, "0.30.0");
    homebrew.upgrade().await?;
    assert_eq!(
        fs::read_to_string(&calls)?,
        "update --quiet\ninfo --json=v2 hn05/tap/shoal\nupgrade hn05/tap/shoal\n"
    );
    Ok(())
}
