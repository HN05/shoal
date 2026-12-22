use std::fs;

use super::*;
use crate::test_support::write_beside_global_config;

struct Fixture {
    home: tempfile::TempDir,
    paths: Paths,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::for_test(home.path());
        Self { home, paths }
    }

    /// A directory below the home holding `files`, each a name and its text.
    fn directory(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let directory = self.home.path().join(name);
        fs::create_dir_all(&directory).unwrap();
        for (file, text) in files {
            let path = directory.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        directory
    }

    fn check(&self, files: &ConfigFiles) -> ConfigCheck {
        check(&self.paths, files)
    }
}

fn outcomes(check: &ConfigCheck) -> Vec<(FileLayer, &'static str)> {
    let kind = |outcome: &Outcome| match outcome {
        Outcome::Valid => "valid",
        Outcome::Invalid { .. } => "invalid",
        Outcome::Unchecked => "unchecked",
    };
    (check.files.iter())
        .map(|file| (file.layer, kind(&file.outcome)))
        .collect()
}

fn error(check: &ConfigCheck, layer: FileLayer) -> String {
    let file = check.files.iter().find(|file| file.layer == layer).unwrap();
    match &file.outcome {
        Outcome::Invalid { error } => error.clone(),
        outcome => panic!("{layer} is {outcome:?}, not invalid"),
    }
}

#[test]
fn absent_global_files_are_valid_and_combine_with_nothing() {
    let fixture = Fixture::new();
    let check = fixture.check(&ConfigFiles::default());
    assert_eq!(
        outcomes(&check),
        [
            (FileLayer::SharedConfig, "valid"),
            (FileLayer::GlobalConfig, "valid")
        ]
    );
    assert_eq!(check.combined, None);
    assert_eq!(check.files[1].path, Config::path(&fixture.paths));
}

#[test]
fn an_invalid_shared_config_leaves_the_global_file_unchecked() {
    let fixture = Fixture::new();
    write_beside_global_config(&fixture.paths, "shared/config.toml", "unknown_key = 1\n");
    let check = fixture.check(&ConfigFiles::default());
    assert_eq!(
        outcomes(&check),
        [
            (FileLayer::SharedConfig, "invalid"),
            (FileLayer::GlobalConfig, "unchecked")
        ]
    );
    let error = error(&check, FileLayer::SharedConfig);
    assert!(error.contains("unknown_key"), "{error}");
}

#[test]
fn every_repository_file_reports_its_own_error() {
    let fixture = Fixture::new();
    let worktree = fixture.directory("worktree", &[(".shoal.toml", "unknown_worktree_key = 1\n")]);
    let repository = fixture.directory(
        "repository",
        &[(".shoal/config.toml", "[modes.worker]\nworktree = false\n")],
    );
    let check = fixture.check(&ConfigFiles {
        worktree: Some(worktree.clone()),
        repository: Some(repository.clone()),
    });
    assert_eq!(
        outcomes(&check),
        [
            (FileLayer::SharedConfig, "valid"),
            (FileLayer::GlobalConfig, "valid"),
            (FileLayer::WorktreeFile, "invalid"),
            (FileLayer::LocalConfig, "invalid"),
        ]
    );
    let worktree_error = error(&check, FileLayer::WorktreeFile);
    assert!(
        worktree_error.contains("unknown_worktree_key"),
        "{worktree_error}"
    );
    let local_error = error(&check, FileLayer::LocalConfig);
    assert!(
        local_error.contains("modes.worker.worktree"),
        "{local_error}"
    );
    assert_eq!(check.files[2].path, worktree.join(".shoal.toml"));
    assert_eq!(check.files[3].path, repository.join(".shoal/config.toml"));
    assert_eq!(check.combined, Some(Outcome::Unchecked));
}

#[test]
fn files_valid_alone_can_fail_together() {
    let fixture = Fixture::new();
    write_beside_global_config(&fixture.paths, "config.toml", "[ports]\nstart = 5000\n");
    let worktree = fixture.directory(
        "worktree",
        &[(".shoal/config.toml", "[ports]\nend = 4000\n")],
    );
    let check = fixture.check(&ConfigFiles {
        worktree: Some(worktree.clone()),
        repository: None,
    });
    assert_eq!(
        outcomes(&check),
        [
            (FileLayer::SharedConfig, "valid"),
            (FileLayer::GlobalConfig, "valid"),
            (FileLayer::WorktreeFile, "valid"),
        ]
    );
    assert_eq!(check.files[2].path, worktree.join(".shoal/config.toml"));
    let Some(Outcome::Invalid { error }) = &check.combined else {
        panic!("the combination is {:?}", check.combined);
    };
    assert!(error.contains("ports"), "{error}");
}

#[test]
fn a_check_leaves_a_file_in_an_older_format_as_it_is() {
    let fixture = Fixture::new();
    let older = "[machine]\nkeep_awake = true\n";
    write_beside_global_config(&fixture.paths, "config.toml", older);
    let check = fixture.check(&ConfigFiles::default());
    assert!(check.is_valid(), "{check:?}");
    let path = Config::path(&fixture.paths);
    assert_eq!(fs::read_to_string(path).unwrap(), older);
}

#[test]
fn only_repository_directories_supply_shared_repository_settings() {
    let fixture = Fixture::new();
    let file = ".shoal/shared.toml";
    let worktree = fixture.directory("worktree", &[(".git", ""), (file, "")]);
    let repository = fixture.directory("repository", &[(file, "")]);
    let rejected = files_at(&fixture.paths, &worktree.join(file));
    assert!(rejected.is_err(), "{rejected:?}");
    let files = files_at(&fixture.paths, &repository.join(file)).unwrap();
    assert_eq!(files.repository, Some(canonical(&repository).unwrap()));
}

#[test]
fn a_file_stands_for_the_layer_its_place_holds() {
    let fixture = Fixture::new();
    write_beside_global_config(&fixture.paths, "config.toml", "");
    write_beside_global_config(&fixture.paths, "shared/config.toml", "");
    write_beside_global_config(&fixture.paths, "rex.lua", "");
    write_beside_global_config(&fixture.paths, "shared/rex.lua", "");
    let worktree = fixture.directory("worktree", &[(".git", ""), (".shoal/config.toml", "")]);
    let committed = fixture.directory("committed", &[(".shoal.toml", "")]);
    let repository = fixture.directory("repository", &[(".shoal/config.toml", "")]);
    let files_at = |path: &Path| files_at(&fixture.paths, path).unwrap();
    let config = Config::path(&fixture.paths);
    let rex = [
        config.with_file_name("rex.lua"),
        config.with_file_name("shared/rex.lua"),
    ];
    for global in [config.clone(), Shared::path(&fixture.paths)]
        .into_iter()
        .chain(rex)
    {
        assert_eq!(files_at(&global), ConfigFiles::default());
    }
    let in_worktree = |directory: &Path| ConfigFiles {
        worktree: Some(canonical(directory).unwrap()),
        repository: None,
    };
    assert_eq!(
        files_at(&worktree.join(".shoal/config.toml")),
        in_worktree(&worktree)
    );
    assert_eq!(
        files_at(&committed.join(".shoal.toml")),
        in_worktree(&committed)
    );
    assert_eq!(
        files_at(&repository.join(".shoal/config.toml")),
        ConfigFiles {
            worktree: None,
            repository: Some(canonical(&repository).unwrap()),
        }
    );
}

#[test]
fn a_file_outside_every_place_is_refused() {
    let fixture = Fixture::new();
    let directory = fixture.directory("drafts", &[("config.toml", "")]);
    let refused = files_at(&fixture.paths, &directory.join("config.toml")).unwrap_err();
    let message = format!("{refused:#}");
    assert!(message.contains("no config file Shoal reads"), "{message}");
}

#[test]
fn checking_a_pending_move_reports_errors_without_moving_the_file() {
    let fixture = Fixture::new();
    write_beside_global_config(&fixture.paths, "shared.toml", "unknown_key = 1\n");
    let previous = Config::path(&fixture.paths).with_file_name("shared.toml");
    let files = files_at(&fixture.paths, &previous).unwrap();
    let check = fixture.check(&files);
    let message = error(&check, FileLayer::SharedConfig);
    assert!(message.contains("unknown_key"), "{message}");
    assert_eq!(check.files[0].path, previous);
    assert!(previous.exists());
    assert!(!Shared::path(&fixture.paths).exists());
}
