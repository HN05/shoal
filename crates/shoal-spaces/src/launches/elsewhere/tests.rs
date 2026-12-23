use shoal_protocol::launches::{Launch, SpaceChoice};

use crate::launches::elsewhere::ensure_carried;

#[test]
fn a_start_on_another_machine_refuses_what_only_this_machine_has() {
    assert!(ensure_carried(&Launch::default(), "laptop").is_ok());
    let refused = |launch: Launch| format!("{:#}", ensure_carried(&launch, "laptop").unwrap_err());
    let here = refused(Launch {
        here: true,
        ..Default::default()
    });
    assert!(here.contains("--here"), "{here}");
    let existing = refused(Launch {
        in_workspace: Some(SpaceChoice::Current),
        ..Default::default()
    });
    assert!(existing.contains("--in"), "{existing}");
}

#[tokio::test]
async fn a_carried_start_joins_the_clone_whose_record_holds_its_origin() {
    const RECORDED: &str = "https://forge.example/team/repo.git";
    let fixture = crate::stand_in::Fixture::new().await;
    let repository = fixture.repository("repo").await;
    let git = |args: &[&str]| shoal_core::test_support::git(&repository.path, args);
    git(&["remote", "add", "origin", RECORDED]);
    fixture.read_origins().await.unwrap();
    git(&[
        "remote",
        "set-url",
        "origin",
        "https://forge.example/team/renamed.git",
    ]);
    let mut launch = Launch {
        forwarded: Some(shoal_protocol::launches::Carried {
            origin: Some(RECORDED.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    (fixture.spaces.take_carried(&*fixture.daemon, &mut launch))
        .await
        .unwrap();
    assert_eq!(launch.repository, Some(repository.id.to_string()));
}
