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
        inherit_config: false,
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
async fn a_dedicated_block_comes_forward_only_in_its_callers_session() -> Result<()> {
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
    *"block inspect block:other"*) echo '{"session_id":"session:2","block":{"window_id":"window:2"}}' ;;
    *"block inspect"*) echo '{"session_id":"session:1","block":{"window_id":"window:1"}}' ;;
    *focus*) echo "$*" >> "$HOME/focused" ;;
    *) exit 9 ;;
esac
"#,
    );
    let socket = root.path().join("rex/control");
    let local = Environment::default().with([
        ("REX_SERVER", format!("unix://{}", socket.display())),
        ("REX_BIN_DIR", bin.display().to_string()),
        ("REX_BLOCK", "block:caller".to_owned()),
    ]);
    let mut place = Origin::created(HostName::Rex, "block:target".into());
    place.data = Server::here(&local)?.data();
    Rex.show(&place, "work", &local).await?;
    let focused = std::fs::read_to_string(root.path().join("rex/focused"))?;
    assert!(focused.contains("block:target"), "{focused}");
    assert!(!Rex.left_running_at(&place, "work", &local).await?);

    let server = Server::recorded(&place.data)?;
    let other_session = local.with([("REX_BLOCK", "block:other")]);
    let personal = local.with([("REX_SERVER", "/personal")]);
    for caller in [&other_session, &personal, &Environment::default()] {
        let viewed = viewed(&server, &place, "session:1", caller).await;
        assert_eq!(viewed, Some(socket.as_path()));
    }
    Ok(())
}

#[tokio::test]
async fn only_a_block_its_running_server_no_longer_knows_was_closed() -> Result<()> {
    let root = tempfile::tempdir()?;
    let rex = root.path().join("bin/rex");
    shoal_core::test_support::install_test_script(
        &rex,
        r#"#!/bin/sh
case "$*" in
    *"block inspect block:open"*) echo '{"session_id":"session:1","block":{"window_id":"window:1"}}' ;;
    *"block inspect block:closed"*) echo 'block target not found' >&2; exit 3 ;;
    *) echo 'no Rex server is running' >&2; exit 1 ;;
esac
"#,
    );
    let env = Environment::default().with([
        ("REX_SERVER", "/personal"),
        ("REX_BIN_DIR", rex.parent().unwrap().to_str().unwrap()),
    ]);
    let block = |id: &str| Origin::created(HostName::Rex, id.into());
    assert!(Rex.closed(&block("block:closed"), &env).await);
    assert!(!Rex.closed(&block("block:open"), &env).await);
    assert!(!Rex.closed(&block("block:unreachable"), &env).await);
    Ok(())
}
