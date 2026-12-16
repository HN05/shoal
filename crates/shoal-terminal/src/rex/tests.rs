use super::*;

#[test]
fn split_placement_opens_splits() {
    let config = crate::config::Rex {
        enabled: true,
        new_window: true,
        placement: Placement::Split,
        window_name: None,
        session_name: "{repo}".into(),
        close_when_done: None,
        nested_zmx: None,
    };
    assert!(options(&config).opens_splits);
}

#[tokio::test]
async fn a_block_whose_rex_is_gone_is_no_place_to_rerun_in() {
    let root = tempfile::tempdir().unwrap();
    // The recorded `rex` is gone; one found elsewhere could not reach the
    // recorded server either, which never is the user's.
    let mut place = Origin::created(HostName::Rex, "block:1".into());
    place.data = [
        (
            "bin_dir".to_owned(),
            root.path().join("gone").display().to_string(),
        ),
        (
            "server".to_owned(),
            root.path().join("rex.sock").display().to_string(),
        ),
    ]
    .into();
    let ran = Rex
        .run_in_place(
            root.path(),
            &place,
            &["/opt/shoal".into()],
            &[],
            &Default::default(),
        )
        .await
        .unwrap();
    assert!(!ran);
}

#[tokio::test]
async fn a_focused_window_on_another_rex_server_selects_its_app() -> Result<()> {
    let root = tempfile::tempdir()?;
    let binary = root
        .path()
        .join("rex/releases/pinned")
        .join(crate::managed_rex::PROGRAM);
    let bin = binary.parent().unwrap();
    shoal_core::test_support::install_test_script(
        &binary,
        r#"#!/bin/sh
case "$*" in
    *"block inspect"*) echo '{"session_id":"session:1","block":{"window_id":"window:1"}}' ;;
    *"client ls"*) echo '{"clients":[{"client_id":"app:1","connection_state":"connected","info":{"kind":"app","platform":"macos"}}]}' ;;
    *"-C app:1 do session.select"*) echo "$*" >> "$HOME/selected" ;;
    *focus*) ;;
    *) exit 9 ;;
esac
"#,
    );
    let config = crate::config::Config::from_toml("terminal.default_host = 'rex'")?
        .resolve(&Default::default())?;
    let host = crate::Configured::named(&config, HostName::Rex);
    let socket = root.path().join("rex/control");
    let local = Environment::default().with([
        ("REX_SERVER", format!("unix://{}", socket.display())),
        ("REX_BIN_DIR", bin.display().to_string()),
        ("REX_BLOCK", "block:caller".to_owned()),
    ]);
    let mut place = Origin::created(HostName::Rex, "block:target".into());
    place.data = Server::here(&local)?.data();
    let selected = root.path().join("rex/selected");
    crate::show_opened(&host, &Rex, (&place, "work"), &local).await?;
    Rex.show(&place, "work", &local).await?;
    assert!(!selected.exists(), "{selected:?}");
    let personal = local.with([("REX_SERVER", "/personal")]);
    crate::show_opened(&host, &Rex, (&place, "work"), &personal).await?;
    Rex.show(&place, "work", &personal).await?;
    let calls = std::fs::read_to_string(selected)?;
    assert_eq!(calls.lines().count(), 2, "{calls}");
    assert!(
        calls
            .lines()
            .all(|line| line.contains("window_id=window:1")),
        "{calls}"
    );
    Ok(())
}
