use std::{path::Path, time::Duration};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::json;
use shoal_rex::{
    BlockRef,
    control::{ClientInfo, ClientKind, Control, EventScope, Subscription},
};
use tokio::{
    io::AsyncReadExt as _,
    sync::{mpsc, watch},
    task::JoinHandle,
};

use super::{Ended, Screen, terminal::Size, view};
use crate::managed_rex::fixture::{self, Pinned};

const WAIT: Duration = Duration::from_secs(30);
const UP: &str = "\x1b[A";
const CTRL_X: &str = "\x18";
/// How a paint of the block's screen starts.
const PAINTED: &str = "\x1b[H\x1b[2J";

/// A view on a terminal the test types into and reads.
struct Viewer {
    typed: mpsc::Sender<Vec<u8>>,
    shown: watch::Receiver<Vec<u8>>,
    _size: watch::Sender<Size>,
    view: JoinHandle<Result<Ended>>,
}

impl Viewer {
    fn open(socket: &Path, block: &BlockRef, columns: u16, rows: u16) -> Self {
        let (typed, input) = mpsc::channel(16);
        let (size_sender, size) = watch::channel(Size { columns, rows });
        let (output, mut reading) = tokio::io::duplex(1 << 20);
        let (show, shown) = watch::channel(Vec::new());
        tokio::spawn(async move {
            let mut buffer = [0; 4096];
            while let Ok(read @ 1..) = reading.read(&mut buffer).await {
                show.send_modify(|shown| shown.extend_from_slice(&buffer[..read]));
            }
        });
        let screen = Screen {
            input,
            size,
            output: Box::pin(output),
        };
        let (socket, block) = (socket.to_owned(), block.block.clone());
        let view = tokio::spawn(async move { view(&socket, &block, screen).await });
        Self {
            typed,
            shown,
            _size: size_sender,
            view,
        }
    }

    async fn types(&self, text: &str) -> Result<()> {
        self.typed.send(text.as_bytes().to_vec()).await?;
        Ok(())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.shown.borrow()).into_owned()
    }

    /// What the view showed once it passes `check`, which `wanted` describes.
    async fn shown_until(&mut self, wanted: &str, check: impl Fn(&str) -> bool) -> Result<String> {
        let shown = self
            .shown
            .wait_for(|shown| check(&String::from_utf8_lossy(shown)));
        let shown = match tokio::time::timeout(WAIT, shown).await {
            Ok(Ok(shown)) => Some(String::from_utf8_lossy(&shown).into_owned()),
            Ok(Err(_)) | Err(_) => None,
        };
        shown.with_context(|| format!("the view never showed {wanted}: {:?}", self.text()))
    }

    async fn shows(&mut self, marker: &str) -> Result<String> {
        self.shown_until(&format!("{marker:?}"), |shown| shown.contains(marker))
            .await
    }

    async fn painted(&mut self, paints: usize) -> Result<()> {
        let painted = |shown: &str| shown.matches(PAINTED).count() >= paints;
        self.shown_until(&format!("{paints} paints"), painted)
            .await
            .map(drop)
    }

    async fn ends(self) -> Result<(Ended, String)> {
        let ended = tokio::time::timeout(WAIT, self.view)
            .await
            .context("the view did not end")???;
        Ok((
            ended,
            String::from_utf8_lossy(&self.shown.borrow()).into_owned(),
        ))
    }
}

/// A program that logs each byte it reads as hex with the terminal's size at that moment, and
/// draws on request: `c` copies to the clipboard, `a` enters the alternate screen with
/// bracketed paste, `g` shows an image.
fn recorder(log: &Path) -> String {
    format!(
        r#"stty raw -echo
while :; do
  byte=$(dd bs=1 count=1 2>/dev/null | od -An -tx1 | tr -d ' \n')
  [ -n "$byte" ] || continue
  printf '%s ' "$byte" >> '{log}'
  printf 'IN %s %s\r\n' "$byte" "$(stty size)"
  case $byte in
    63) printf '\033]52;c;aGk=\007' ;;
    61) printf '\033[?1049h\033[?2004hALTERNATE\r\n' ;;
    67) printf '\033_Gf=100,a=T;iVBORw0KGgo=\033\\' ;;
  esac
done"#,
        log = log.display()
    )
}

struct Recorded<'a> {
    server: &'a Pinned,
    block: BlockRef,
    window: String,
    log: std::path::PathBuf,
    control: Control,
}

impl Recorded<'_> {
    fn socket(&self) -> &Path {
        &self.server.endpoint.socket
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    async fn logged(&self, expected: &str) -> Result<()> {
        let waiting = async {
            while self.log() != expected {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        match tokio::time::timeout(WAIT, waiting).await {
            Ok(()) => Ok(()),
            Err(_) => bail!("the program read {:?}, not {expected:?}", self.log()),
        }
    }

    async fn size(&self) -> Result<(u16, u16)> {
        let size = self.control.terminal_size(&self.block).await?;
        Ok((size.columns, size.rows))
    }

    async fn sized(&self, expected: (u16, u16)) -> Result<()> {
        let waiting = async {
            loop {
                match self.size().await {
                    Ok(size) if size == expected => return Ok(()),
                    Ok(_) => tokio::time::sleep(Duration::from_millis(20)).await,
                    Err(error) => return Err(error),
                }
            }
        };
        tokio::time::timeout(WAIT, waiting)
            .await
            .with_context(|| format!("the block never took the size {expected:?}"))?
    }
}

/// A control client that only reads what the test checks.
async fn observer(socket: &Path) -> Result<Control> {
    let client = ClientInfo {
        kind: ClientKind::Other,
        name: "shoal-test".into(),
        version: "0".into(),
    };
    let subscription = Subscription {
        scope: EventScope::Session,
        sessions: Vec::new(),
        terminal_tickets: false,
    };
    Ok(Control::connect(socket, client, subscription).await?.0)
}

/// Waits until the block's screen, as text, passes `check`.
async fn screen_until(
    control: &Control,
    block: &BlockRef,
    check: impl Fn(&str) -> bool,
) -> Result<()> {
    let args = json!({
        "session_id": block.session,
        "block_id": block.block,
        "args": { "format": "text" },
    });
    let mut text = String::new();
    let waiting = async {
        loop {
            let reply: shoal_rex::control::Reply<serde_json::Value> = control
                .call("com.superlogical.terminal.format", args.clone())
                .await?;
            text = reply.value["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if check(&text) {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    match tokio::time::timeout(WAIT, waiting).await {
        Ok(done) => done,
        Err(_) => bail!("the screen never passed the check: {text}"),
    }
}

async fn recorded(server: &Pinned) -> Result<Recorded<'_>> {
    let log = server.state.join("read.log");
    let script = recorder(&log);
    let created = fixture::request(
        &server.endpoint,
        &[
            "new",
            "viewed",
            "--json",
            "--shell=none",
            "--",
            "/bin/sh",
            "-c",
            &script,
        ],
    )
    .await?;
    let created: serde_json::Value = serde_json::from_slice(&created)?;
    let window = created["initial_windows"][0]["window_id"].as_str();
    let block = created["initial_windows"][0]["block_ids"][0].as_str();
    let block = BlockRef {
        session: shoal_rex::SessionId::new(created["session_id"].as_str().context("session")?),
        block: shoal_rex::BlockId::new(block.context("block")?),
    };
    let control = observer(&server.endpoint.socket).await?;
    Ok(Recorded {
        server,
        block,
        window: window.context("window")?.to_owned(),
        log,
        control,
    })
}

#[tokio::test]
async fn viewers_share_a_real_block_and_hand_its_size_over_with_the_first_key() -> Result<()> {
    let Some(server) = fixture::pinned().await? else {
        return Ok(());
    };
    let recorded = recorded(&server).await?;
    let mut first = Viewer::open(recorded.socket(), &recorded.block, 100, 30);
    recorded.sized((100, 30)).await?;
    let mut second = Viewer::open(recorded.socket(), &recorded.block, 90, 20);

    passive_viewing_leaves_the_size_alone(&recorded, &first, &mut second).await?;
    each_handoff_applies_the_size_before_the_first_key(&recorded, &mut first, &mut second).await?;
    let (ended, left) = first.ends_after_detach().await?;
    assert_eq!(ended, Ended::Detached);
    assert!(
        left.ends_with(shoal_core::execution::INPUT_MODES_RESET),
        "{left:?}"
    );
    recorded.sized((90, 20)).await?;

    a_new_view_restores_the_screen_without_side_effects(&recorded, &mut second).await?;
    a_moved_block_stays_in_view(&recorded, &mut second).await?;
    closing_the_block_ends_the_view(&recorded, second).await
}

impl Viewer {
    async fn ends_after_detach(self) -> Result<(Ended, String)> {
        self.types("\x1c").await?;
        self.ends().await
    }
}

async fn passive_viewing_leaves_the_size_alone(
    recorded: &Recorded<'_>,
    first: &Viewer,
    second: &mut Viewer,
) -> Result<()> {
    second.painted(1).await?;
    // The second terminal answers queries and reports focus, which nobody typed.
    second.types("\x1b[?62;22c\x1b[I").await?;
    first.types("w").await?;
    recorded.logged("77 ").await?;
    assert_eq!(recorded.size().await?, (100, 30));
    Ok(())
}

async fn each_handoff_applies_the_size_before_the_first_key(
    recorded: &Recorded<'_>,
    first: &mut Viewer,
    second: &mut Viewer,
) -> Result<()> {
    let mut log = String::from("77 ");
    for (key, hex) in [(UP, "1b 5b 41 "), ("x", "78 "), (CTRL_X, "18 ")] {
        for (viewer, size) in [(&mut *second, "20 90"), (&mut *first, "30 100")] {
            viewer.types(key).await?;
            log.push_str(hex);
            recorded.logged(&log).await?;
            let first_byte = &hex[..2];
            viewer.shows(&format!("IN {first_byte} {size}")).await?;
        }
    }
    Ok(())
}

async fn a_new_view_restores_the_screen_without_side_effects(
    recorded: &Recorded<'_>,
    second: &mut Viewer,
) -> Result<()> {
    second.types("cga").await?;
    let shown = second.shows("ALTERNATE").await?;
    assert_eq!(shown.matches("\x1b]52;c;aGk=\x07").count(), 1, "{shown:?}");
    assert!(
        shown.contains("\x1b_Gf=100,a=T;iVBORw0KGgo=\x1b\\"),
        "{shown:?}"
    );

    let mut third = Viewer::open(recorded.socket(), &recorded.block, 90, 20);
    let painted = third.shows("ALTERNATE").await?;
    for restored in ["\x1b[?1049h", "\x1b[?2004h"] {
        assert!(painted.contains(restored), "{restored:?} in {painted:?}");
    }
    assert!(!painted.contains("\x1b]52"), "{painted:?}");
    let (_, left) = third.ends_after_detach().await?;
    assert!(left.contains("\x1b[?1049l\x1b[!p"), "{left:?}");
    Ok(())
}

async fn a_moved_block_stays_in_view(recorded: &Recorded<'_>, second: &mut Viewer) -> Result<()> {
    let other = fixture::new_block(&recorded.server.endpoint, "other", &["/bin/sh"]).await?;
    let moved = json!({
        "session_id": recorded.block.session,
        "window_id": recorded.window,
        "to_session_id": other.session,
    });
    let paints = second.text().matches(PAINTED).count();
    (recorded.control)
        .call::<serde_json::Value>("session.transfer_window", moved)
        .await?;
    second.painted(paints + 1).await?;
    let holder = recorded.control.session_of(&recorded.block.block).await?;
    ensure!(holder.as_ref() == Some(&other.session), "{holder:?}");
    let before = recorded.log();
    second.types("z").await?;
    recorded.logged(&format!("{before}7a ")).await
}

async fn closing_the_block_ends_the_view(recorded: &Recorded<'_>, viewer: Viewer) -> Result<()> {
    let Some(session) = recorded.control.session_of(&recorded.block.block).await? else {
        bail!("the block closed early");
    };
    let close = json!({ "session_id": session, "block_id": recorded.block.block });
    (recorded.control)
        .call::<serde_json::Value>("block.close", close)
        .await?;
    let (ended, _) = viewer.ends().await?;
    assert_eq!(ended, Ended::Closed);
    Ok(())
}

type ScreenCheck = fn(&str) -> bool;

/// An editor the block runs, which the test finds on this process's `PATH`.
struct Editor {
    program: &'static str,
    args: &'static [&'static str],
    /// Keys that start inserting text.
    insert: &'static str,
    /// What the editor shows once it reads keys.
    ready: &'static str,
    /// Keys that save the file and quit after `hello` was typed, each with a check of the
    /// screen once the editor read them.
    save: &'static [(&'static str, ScreenCheck)],
}

fn any_screen(_: &str) -> bool {
    true
}

const EDITORS: &[Editor] = &[
    Editor {
        program: "nano",
        args: &[],
        insert: "",
        ready: "Exit",
        save: &[
            (CTRL_X, |screen| screen.contains("Save modified buffer")),
            // Pico and older nano ask for the "File Name to Write", nano 9 to "Write to File".
            ("y", |screen| {
                screen.contains("ile Name to ") || screen.contains("Write to File")
            }),
            ("\r", any_screen),
        ],
    },
    Editor {
        program: "nvim",
        args: &["--clean", "-n"],
        insert: "i",
        ready: "~",
        save: &[
            ("\x1b", |screen| !screen.contains("-- INSERT --")),
            (":wq\r", any_screen),
        ],
    },
];

#[tokio::test]
async fn editors_take_keys_from_each_viewer_in_turn() -> Result<()> {
    let Some(server) = fixture::pinned().await? else {
        return Ok(());
    };
    for editor in EDITORS {
        let Some(program) = crate::fsutil::executables::find_executable(
            editor.program.as_ref(),
            crate::env::inherited_path(),
        ) else {
            eprintln!("skipped {}: not installed", editor.program);
            continue;
        };
        let file = server.state.join(format!("{}.txt", editor.program));
        let program = program.to_str().context("program path")?;
        let file_name = file.to_str().context("file path")?;
        let mut command = vec![program];
        command.extend(editor.args);
        command.push(file_name);
        let block = fixture::new_block(&server.endpoint, editor.program, &command).await?;
        let socket = &server.endpoint.socket;
        let mut first = Viewer::open(socket, &block, 80, 24);
        first.shows(editor.ready).await?;
        let second = Viewer::open(socket, &block, 100, 30);
        let control = observer(socket).await?;
        first.types(&format!("{}hel", editor.insert)).await?;
        screen_until(&control, &block, |screen| screen.contains("hel")).await?;
        second.types("lo").await?;
        screen_until(&control, &block, |screen| screen.contains("hello")).await?;
        let size = control.terminal_size(&block).await?;
        assert_eq!((size.columns, size.rows), (100, 30), "{}", editor.program);
        for (keys, check) in editor.save {
            second.types(keys).await?;
            screen_until(&control, &block, check).await?;
        }
        let saved = async {
            loop {
                match std::fs::read_to_string(&file) {
                    Ok(text) if text.trim_end() == "hello" => return,
                    _ => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            }
        };
        tokio::time::timeout(WAIT, saved).await.with_context(|| {
            format!("{} did not save hello: {:?}", editor.program, second.text())
        })?;
        drop((first, second));
    }
    Ok(())
}
