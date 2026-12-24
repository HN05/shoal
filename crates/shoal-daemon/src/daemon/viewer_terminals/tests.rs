use std::ffi::OsStr;

use super::*;

#[tokio::test]
async fn the_worker_runs_with_the_viewer_s_term_on_no_host_s_terminal() {
    let (_pty, terminal) = pty::open(None).unwrap();
    let command = worker_command(&["shoal".into()], Some("xterm-ghostty"), terminal, None);
    let command = command.unwrap();
    let envs: Vec<_> = command.as_std().get_envs().collect();
    assert!(
        envs.contains(&(OsStr::new("TERM"), Some(OsStr::new("xterm-ghostty")))),
        "{envs:?}"
    );
    // A daemon started inside tmux would otherwise switch its own client.
    for inherited in ["TMUX", "TMUX_PANE", "ZELLIJ", "HERDR_PANE_ID"] {
        assert!(
            envs.contains(&(OsStr::new(inherited), None)),
            "{inherited}: {envs:?}"
        );
    }
}

#[tokio::test]
async fn the_viewer_hears_a_report_the_attach_writes_after_its_terminal_closes() -> Result<()> {
    let left = serde_json::to_string(&AttachReport::Left { open: true })?;
    // The terminal closes well before the report comes, as when the
    // attach's last step outlasts the host's client.
    let script = "exec 0<&- 1>&- 2>&-; sleep 0.3; printf '%s\\n' \"$1\" >&3";
    let argv = ["sh", "-c", script, "sh", &left].map(std::ffi::OsString::from);
    let home = tempfile::tempdir()?;
    let mut terminal =
        ViewerTerminal::start(&argv, &Terminal::default(), home.path(), Reports::Yes)?;
    let (viewer, relayed) = UnixStream::pair()?;
    let reader = relayed.into_split().0;
    let mut input = ViewerInput::start(terminal.pty.clone(), reader, Pastes::none());
    let mut shown = Vec::new();
    let status = loop {
        match terminal.next(&mut input).await? {
            Some(Step::Show(frame)) => shown.push(frame),
            Some(Step::Ended(status)) => break status,
            None => anyhow::bail!("the viewer went"),
        }
    };
    input.stop().await;
    drop(viewer);
    assert!(status.success(), "{status}");
    assert!(
        (shown.iter()).any(|frame| matches!(frame, FromSession::Left(true))),
        "{shown:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_pasted_file_reaches_the_terminal_in_order_with_the_keys() -> Result<()> {
    let (temp, manager) = crate::daemon::test_support::manager().await;
    let checkout = crate::daemon::test_support::repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let viewed = (manager.create_workspace(&repo.id, "viewed".into(), None, None, None)).await?;
    let image = temp.path().join("screenshot.png");
    std::fs::write(&image, b"png")?;
    let selector = shoal_protocol::space_names::SpaceSelector::id(&viewed.id);
    let attacher = crate::daemon::workspace_files::Attacher::User;
    let file = (manager.spaces)
        .add_attached_files(&*manager, &selector, vec![image.into()], &attacher)
        .await?
        .remove(0);
    // The terminal shows what it is typed, byte for byte, once raw.
    let script = "stty raw -echo; printf raw; exec cat";
    let argv = ["sh", "-c", script].map(std::ffi::OsString::from);
    let mut terminal =
        ViewerTerminal::start(&argv, &Terminal::default(), temp.path(), Reports::No)?;
    let (viewer, relayed) = UnixStream::pair()?;
    let pastes = Pastes::from_space(manager.clone(), viewed.id.clone());
    let mut input = ViewerInput::start(terminal.pty.clone(), relayed.into_split().0, pastes);
    let mut keys = FramedWrite::new(viewer, AttachCodec::<ToSession>::default());
    // The terminal echoes the keys once `cat` reads them, while a notice
    // reaches the screen at once, so the two are told apart.
    let mut shown = Shown::default();
    let mut show_until = async |shows: &dyn Fn(&Shown) -> bool| -> Result<()> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while !shows(&shown) {
            let next = tokio::time::timeout_at(deadline, terminal.next(&mut input)).await;
            match next.map_err(|_| anyhow::anyhow!("shown so far: {shown:?}"))?? {
                Some(Step::Show(FromSession::Screen(bytes))) => shown.add(&bytes),
                step => anyhow::bail!("shown {shown:?}, then another step: {}", step.is_some()),
            }
        }
        Ok(())
    };
    show_until(&|shown| shown.echoed.contains("raw")).await?;
    keys.send(ToSession::PasteFile(file.id)).await?;
    keys.send(ToSession::Keys(b"<after>".to_vec())).await?;
    keys.send(ToSession::PasteFile(file.id + 1)).await?;
    let path = file.path().unwrap().display().to_string();
    let expected = format!("\x1b[200~{path}\x1b[201~<after>");
    show_until(&|shown| shown.echoed.contains(&expected) && !shown.notices.is_empty()).await?;
    let missing = format!("has no attached file {}", file.id + 1);
    assert!(shown.notices[0].contains(&missing), "{shown:?}");
    input.stop().await;
    Ok(())
}

/// What a viewer's terminal showed: the terminal's own output, and apart
/// from it the notices about pasted files.
#[derive(Debug, Default)]
struct Shown {
    echoed: String,
    notices: Vec<String>,
}

impl Shown {
    fn add(&mut self, screen: &[u8]) {
        let screen = String::from_utf8_lossy(screen);
        if screen.starts_with(pasting::NOT_TYPED) {
            self.notices.push(screen.into_owned());
        } else {
            self.echoed.push_str(&screen);
        }
    }
}
