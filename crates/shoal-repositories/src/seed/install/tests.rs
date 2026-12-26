use std::fs;

use anyhow::Result;
use shoal_core::test_support::subvolumes::FakeSubvolumes;

use super::*;
use crate::seed::{
    displaced::Staging,
    tests::{built, copy, freeze_with, set_time, time},
};

#[tokio::test]
async fn files_changed_after_the_listing_began_keep_their_times() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let files = ["out/app", "src/same", "src/saved", "src/dated", "lib/old"];
    let layout = built(temp.path(), &files);
    let tracked = &files[1..];
    for file in tracked {
        set_time(&layout.worktree().join(file), 100);
    }
    let paths = vec!["out".to_owned()];
    let unmodified = tracked.iter().map(|&file| file.to_owned()).collect();
    let volumes = FakeSubvolumes::unsupported();
    freeze_with(&copy, &volumes, &layout, "c1", &paths, unmodified).await?;
    let snapshot = Snapshot::open(&layout)?.unwrap();
    let root = temp.path().join("workspace");
    for file in tracked {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, file)?;
    }
    let staging = Staging::of(&layout);
    let staged = staging.prepare(&paths)?;
    (snapshot.clone_outputs_with(&copy, &staged, &paths, None)).await?;

    let listed = Listed {
        began: staging.now()?,
        changed: HashSet::new(),
    };
    fs::write(root.join("src/saved"), "saved")?;
    // As a tool that keeps the times of the files it copies.
    set_time(&root.join("src/dated"), 50);
    let dates = Dates::touch_changed(&snapshot, &root, &listed)?;
    fs::write(root.join("lib/new"), "added")?;
    staging.swap(&root, &paths)?;
    dates.restore()?;

    assert_eq!(time(&root.join("src/same")), 100);
    assert_eq!(time(&root.join("src/dated")), 50);
    for changed in ["src/saved", "lib"] {
        assert!(time(&root.join(changed)) > 100, "{changed}");
    }
    Ok(())
}
