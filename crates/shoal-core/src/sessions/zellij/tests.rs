use std::{
    io::Read as _,
    os::{fd::FromRawFd as _, unix::process::CommandExt as _},
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
};

use super::*;
use crate::test_support::printed;

#[test]
fn places_name_their_session_and_pane() {
    assert_eq!(
        parse_place("shoal: repo:terminal_3"),
        Some(PaneRef {
            session: "shoal: repo",
            pane: "terminal_3",
        })
    );
    assert_eq!(parse_place("repo:plugin_2"), None);
    assert_eq!(parse_place(":terminal_1"), None);
    assert_eq!(parse_place("terminal_1"), None);
    assert_eq!(pane_of_number("4").as_deref(), Some("terminal_4"));
    assert_eq!(pane_of_number("x"), None);
    assert_eq!(pane_number("terminal_4").unwrap(), "4");
    assert!(pane_number("plugin_4").is_err());
}

#[test]
fn servers_are_zellij_listening_on_a_socket() {
    let process = |arguments: &[&str]| CommandLine {
        pid: 14016,
        parent: 1,
        arguments: arguments.iter().map(Into::into).collect(),
    };
    let server = process(&[
        "/opt/homebrew/bin/zellij",
        "--server",
        "/tmp/z s/contract_version_1/my repo",
    ]);
    assert_eq!(
        listening(&server),
        Some(Listening {
            server: Server {
                pid: 14016,
                parent: 1,
                socket_dir: PathBuf::from("/tmp/z s"),
            },
            socket: "my repo".into(),
        })
    );
    let client = process(&["zellij", "attach", "my-repo"]);
    assert_eq!(listening(&client), None);
    let other = process(&[
        "/bin/sh",
        "-c",
        "x",
        "--server",
        "/tmp/z/contract_version_1/repo",
    ]);
    assert_eq!(listening(&other), None);
}

/// A server whose socket the session names serves it, as Zellij before
/// 0.46 names sockets; otherwise a server that started for the session,
/// whose socket an ID names.
#[test]
fn a_session_is_served_by_its_socket_or_the_server_started_for_it() {
    let listening = |pid, socket: &str| Listening {
        server: Server {
            pid,
            parent: 1,
            socket_dir: PathBuf::from("/tmp/z"),
        },
        socket: socket.into(),
    };
    // Server N started for session `idN`. Zellij before 0.46 renamed the
    // first's socket with its session, and the third's socket is an ID.
    let started_as = |pid| Some(OsString::from(format!("id{pid}")));
    let servers = || {
        vec![
            listening(1, "repo"),
            listening(2, "id1"),
            listening(3, "b56861592ede"),
        ]
    };
    let pids = |servers: Vec<Server>| servers.iter().map(|s| s.pid).collect::<Vec<_>>();
    assert_eq!(pids(serving(servers(), "repo", started_as)), [1]);
    assert_eq!(pids(serving(servers(), "id1", started_as)), [2]);
    assert_eq!(pids(serving(servers(), "id3", started_as)), [3]);
    assert_eq!(pids(serving(servers(), "other", started_as)), [0; 0]);
}

#[test]
fn a_server_starting_a_pane_is_still_one_server() {
    let server = |pid, parent, dir: &str| Server {
        pid,
        parent,
        socket_dir: PathBuf::from(dir),
    };
    let forked = vec![server(10, 1, "/tmp/a"), server(11, 10, "/tmp/a")];
    assert_eq!(without_forks(forked), [server(10, 1, "/tmp/a")]);
    let separate = vec![server(10, 1, "/tmp/a"), server(20, 1, "/tmp/b")];
    assert_eq!(without_forks(separate.clone()), separate);
}

#[test]
fn panes_list_terminals_without_plugins() {
    let listed = r#"[
        {"id": 0, "is_plugin": true, "tab_id": 0, "tab_name": "Tab #1", "plugin_url": "tab-bar"},
        {"id": 2, "is_plugin": false, "tab_id": 1, "tab_name": "work", "exited": true,
         "pane_command": "/bin/zsh -l", "pane_cwd": "/work"}
    ]"#;
    assert_eq!(
        parse_panes(listed).unwrap(),
        [Pane {
            id: "terminal_2".into(),
            tab: 1,
            tab_name: "work".into(),
            command: Some("/bin/zsh -l".into()),
            exited: true,
        }]
    );
    assert!(parse_panes("").unwrap().is_empty());
    assert!(parse_panes("caller [Created 0s ago]\n").is_err());
}

#[test]
fn the_users_plugins_are_panes_but_layout_bars_are_not() {
    let listed = r#"[
        {"id": 1, "is_plugin": true, "tab_id": 0, "plugin_url": "tab-bar"},
        {"id": 2, "is_plugin": true, "tab_id": 0, "plugin_url": "zellij:status-bar"},
        {"id": 0, "is_plugin": true, "tab_id": 0, "plugin_url": "zellij:link", "is_suppressed": true},
        {"id": 4, "is_plugin": true, "tab_id": 0, "plugin_url": "zellij:strider"},
        {"id": 3, "is_plugin": false, "tab_id": 0}
    ]"#;
    let panes = parse_panes(listed).unwrap();
    let ids: Vec<&str> = panes.iter().map(|pane| pane.id.as_str()).collect();
    assert_eq!(ids, ["plugin_4", "terminal_3"]);
    assert!(!panes[0].is_terminal() && panes[1].is_terminal());
    // The plugin keeps the tab from closing with the terminal.
    assert!(!alone_in_tab(&panes[1], &panes));
    assert!(alone_in_tab(&panes[1], &panes[1..]));
}

#[test]
fn a_pane_opened_without_an_answer_is_the_new_one_in_its_tab() {
    let pane = |id: &str, tab: u64, tab_name: &str| Pane {
        id: id.into(),
        tab,
        tab_name: tab_name.into(),
        command: None,
        exited: false,
    };
    let users = pane("terminal_0", 0, "Tab #1");
    let other = pane("terminal_1", 1, "placed");
    let before = [users.clone(), other.clone()];
    let tab = pane("terminal_2", 2, "placed");
    assert_eq!(printed_tab("2\n", &before), Some(2));
    assert_eq!(printed_tab("", &before), None);
    // Another command's answer: a tab listed before, or no tab at all.
    assert_eq!(printed_tab("1\n", &before), None);
    assert_eq!(printed_tab("[]", &before), None);
    assert!(opened_tab(&tab, Some(2), "placed", &before));
    assert!(!opened_tab(&other, Some(2), "placed", &before));
    // Without the tab Zellij printed, the new pane in a tab of that name.
    assert!(opened_tab(&tab, None, "placed", &before));
    assert!(!opened_tab(&other, None, "placed", &before));
    assert!(!opened_tab(&tab, None, "elsewhere", &before));

    let split = pane("terminal_3", 0, "Tab #1");
    assert!(opened_split(&split, "terminal_3", "terminal_0", &before));
    assert!(!opened_split(&tab, "terminal_3", "terminal_0", &before));
    // Another command's answer: a pane listed before, or no pane at all.
    assert!(opened_split(&split, "terminal_1", "terminal_0", &before));
    assert!(opened_split(&split, "2", "terminal_0", &before));
    // Without the pane Zellij printed, the new pane in the split's tab.
    assert!(opened_split(&split, "", "terminal_0", &before));
    assert!(!opened_split(&users, "", "terminal_0", &before));
    assert!(!opened_split(&tab, "", "terminal_0", &before));
    assert!(!opened_split(&split, "", "terminal_9", &before));
}

#[test]
fn clients_and_sessions_read_their_listings() {
    let clients = "CLIENT_ID ZELLIJ_PANE_ID RUNNING_COMMAND\n1         terminal_1     sleep 60\n2 terminal_0 N/A\n";
    assert_eq!(parse_clients(clients), ["terminal_1", "terminal_0"]);
    let sessions =
        "my repo [Created 2m ago] (EXITED - attach to resurrect)\nwork [Created 1s ago] \n";
    assert_eq!(parse_sessions(sessions), ["my repo", "work"]);
}

#[test]
fn session_names_are_free_short_and_without_slashes() {
    assert_eq!(free_session_name("repo: a/b", 20, &[]), "repo: a_b");
    let taken = ["work".to_owned(), "work-2".to_owned()];
    assert_eq!(free_session_name("work", 20, &taken), "work-3");
    let long = free_session_name("a very long repository: and a branch", 20, &[]);
    assert_eq!(long, "a very long reposito");
    assert_eq!(free_session_name("ééééééééééé", 20, &[]).len(), 20);
    assert_eq!(free_session_name("login-fix", 5, &[]), "login");
    let taken = ["login".to_owned()];
    assert_eq!(free_session_name("login-fix", 5, &taken), "log-2");
}

#[test]
fn session_names_leave_room_for_the_socket_path() {
    let deep = Zellij {
        socket_dir: Some(PathBuf::from(format!("/{}", "d".repeat(75)))),
    };
    assert_eq!(deep.name_room(), 7);
}

#[test]
fn sessions_are_the_same_only_in_one_socket_directory() {
    let at = |dir: Option<&str>| Zellij {
        socket_dir: dir.map(PathBuf::from),
    };
    assert!(at(Some("/tmp/a")).same_sessions(&at(Some("/tmp/a"))));
    assert!(!at(Some("/tmp/a")).same_sessions(&at(Some("/tmp/b"))));
    assert!(!at(Some("/tmp/a")).same_sessions(&at(None)));
    assert!(at(None).same_sessions(&at(None)));
}

#[test]
fn screens_keep_their_last_lines() {
    assert_eq!(last_lines("one\ntwo\nthree\n\n\n", 2), "two\nthree\n");
    assert_eq!(last_lines("one\n", 5), "one\n");
}

#[test]
fn versions_read_major_and_minor() {
    assert_eq!(parse_version("zellij 0.45.1\n"), Some((0, 45)));
    assert_eq!(parse_version("zellij 0.44.3"), Some((0, 44)));
    assert!(parse_version("zellij 0.44.3").is_some_and(|version| version < OLDEST));
    assert!(parse_version("zellij 1.0.0").is_some_and(|version| version >= OLDEST));
    assert_eq!(parse_version("zellij"), None);
}

#[test]
fn a_missing_session_lists_nothing() {
    assert!(nothing_to_list("There is no active session!"));
    assert!(nothing_to_list("No active zellij sessions found."));
    assert!(nothing_to_list(
        "Session 'gone' not found. The following sessions are active:"
    ));
    assert!(!nothing_to_list("Permission denied"));
    let missing = "Session 'busy' not found. The following sessions are active:\n";
    assert_eq!(
        listed(&exited(1, "", missing)).ok(),
        Some(Reply::Unanswered)
    );
    assert_eq!(
        listed(&exited(0, "[]", "")).ok(),
        Some(Reply::Answered("[]".to_owned()))
    );
    // Among several other sessions, Zellij lists them and succeeds.
    let others = "caller [Created 0s ago]\ndemo [Created 0s ago]\n";
    assert_eq!(
        listed(&exited(0, others, missing)).ok(),
        Some(Reply::Unanswered)
    );
}

#[test]
fn a_session_without_an_answer_is_reported_missing() {
    let missing = "No session named \"busy\" found.\n  help: Did you mean `busy`?\n";
    assert_eq!(
        killed(&exited(1, missing, "")).ok(),
        Some(Reply::Unanswered)
    );
    assert_eq!(killed(&exited(0, "", "")).ok(), Some(Reply::Answered(())));
    let none = "No active zellij sessions found.";
    assert_eq!(killed(&exited(1, "", none)).ok(), Some(Reply::Answered(())));
    assert!(killed(&exited(1, "Permission denied\n", "")).is_err());
}

#[test]
fn a_pane_listing_without_panes_is_no_answer() {
    assert!(!lists_panes(""));
    assert!(!lists_panes("[]\n"));
    assert!(!lists_panes("[\n]"));
    assert!(lists_panes(
        r#"[{"id": 0, "is_plugin": false, "tab_id": 0}]"#
    ));
    // The tab an earlier `new-tab` opened, which Zellij handed this listing.
    assert!(!lists_panes("1\n"));
    assert!(lists_panes("not a listing"));
}

#[test]
fn a_client_listing_without_its_header_is_no_answer() {
    assert!(!lists_clients(""));
    assert!(!lists_clients("1\n"));
    assert!(lists_clients("CLIENT_ID ZELLIJ_PANE_ID RUNNING_COMMAND\n"));
    assert!(lists_clients(
        "CLIENT_ID ZELLIJ_PANE_ID RUNNING_COMMAND\n1 terminal_0 N/A\n"
    ));
}

#[test]
fn a_dump_without_a_line_is_no_answer() {
    assert!(!shows_screen(""));
    assert!(shows_screen("\n"));
    assert!(shows_screen("sh-5.3$\n"));
}

#[tokio::test(start_paused = true)]
async fn a_session_reported_missing_is_asked_again_while_its_server_runs() {
    let mut replies = vec![Reply::Unanswered, Reply::Unanswered, Reply::Answered("[]")].into_iter();
    let mut asked = 0;
    let answer = asked_while_running(
        || {
            asked += 1;
            std::future::ready(Ok(replies.next().unwrap_or(Reply::Unanswered)))
        },
        || async { Ok(true) },
    )
    .await;
    assert_eq!(answer.ok(), Some(Some("[]")));
    assert_eq!(asked, 3);

    let ended = asked_while_running(
        || async { Ok(Reply::<&str>::Unanswered) },
        || async { Ok(false) },
    )
    .await;
    assert_eq!(ended.ok(), Some(None));

    let busy = asked_while_running(
        || async { Ok(Reply::<&str>::Unanswered) },
        || async { Ok(true) },
    )
    .await;
    assert!(busy.is_err());
}

#[test]
fn an_action_zellij_stops_waiting_for_has_an_unknown_outcome() {
    let unknown = "Action NewTab did not complete within 1s, its outcome is unknown\n";
    assert_eq!(listed(&exited(2, "", unknown)).ok(), Some(Reply::Unknown));
    assert!(listed(&exited(2, "", "Permission denied\n")).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_listing_with_an_unknown_outcome_is_asked_again() {
    let mut replies = vec![Reply::Unknown, Reply::Answered("[]".to_owned())].into_iter();
    let mut asked = 0;
    let answer = asked_while_running(
        || {
            asked += 1;
            let reply = replies.next().unwrap_or(Reply::Unanswered);
            std::future::ready(Ok(reply.listing(|_| true)))
        },
        || async { Ok(true) },
    )
    .await;
    assert_eq!(answer.ok(), Some(Some("[]".to_owned())));
    assert_eq!(asked, 2);
}

#[tokio::test(start_paused = true)]
async fn an_action_with_an_unknown_outcome_is_not_sent_again() {
    let mut replies = vec![Reply::Unanswered, Reply::Unknown].into_iter();
    let mut sent = 0;
    let acted = asked_while_running(
        || {
            sent += 1;
            let reply = replies.next().unwrap_or(Reply::Unanswered);
            std::future::ready(Ok(reply.acted()))
        },
        || async { Ok(true) },
    )
    .await;
    assert_eq!(acted.ok(), Some(Some(Acted::Unknown)));
    assert_eq!(sent, 2);
}

#[test]
fn a_renamed_tab_shows_its_name_only_in_its_own_tab() {
    let pane = |tab, tab_name: &str| Pane {
        id: format!("terminal_{tab}"),
        tab,
        tab_name: tab_name.to_owned(),
        command: None,
        exited: false,
    };
    let panes = [pane(0, "fix login"), pane(1, "Tab #2")];
    assert!(tab_named(&panes, 0, "fix login"));
    assert!(!tab_named(&panes, 1, "fix login"));
}

#[tokio::test(start_paused = true)]
async fn a_session_listed_without_clients_is_asked_again_before_it_counts_as_unshown() {
    let mut listings = vec![false, true].into_iter();
    let mut asked = 0;
    let shown = shown_in_any(|| {
        asked += 1;
        std::future::ready(Ok(listings.next().unwrap_or(false)))
    })
    .await;
    assert_eq!(shown.ok(), Some(true));
    assert_eq!(asked, 2);

    let mut asked = 0;
    let started = tokio::time::Instant::now();
    let shown = shown_in_any(|| {
        asked += 1;
        std::future::ready(Ok(false))
    })
    .await;
    assert_eq!(shown.ok(), Some(false));
    assert_eq!(asked, CLIENTLESS_ASKS);
    assert_eq!(started.elapsed(), UNANSWERED_RETRY * (CLIENTLESS_ASKS - 1));
}

#[tokio::test(start_paused = true)]
async fn a_session_restarted_while_shoal_waits_is_not_asked_again() {
    let mut asked = 0;
    let mut checks = vec![true, false].into_iter();
    let restarted = asked_while_running(
        || {
            asked += 1;
            std::future::ready(Ok(Reply::<&str>::Unanswered))
        },
        || std::future::ready(Ok(checks.next().unwrap_or(true))),
    )
    .await;
    assert_eq!(restarted.ok(), Some(None));
    assert_eq!(asked, 1);
}

/// What a command that exited with `code`, printing `stdout` and `stderr`,
/// leaves.
fn exited(code: i32, stdout: &str, stderr: &str) -> std::process::Output {
    std::process::Output {
        status: std::os::unix::process::ExitStatusExt::from_raw(code << 8),
        stdout: stdout.into(),
        stderr: stderr.into(),
    }
}

/// A Zellij session of its own, in a socket directory short enough for its
/// socket path, started without the runner's Zellij config, home or shell
/// and ended on drop, with a client on a terminal of its own showing it,
/// since Zellij drops tabs opened in a session no client shows; `None`
/// without Zellij on PATH, which these tests then skip. A test that fails
/// reports what Zellij showed of the session.
struct Isolated {
    dir: tempfile::TempDir,
    zellij: Zellij,
    session: String,
    client: std::process::Child,
    /// What the client's terminal showed.
    screen: Arc<Mutex<Screen>>,
    /// The environment the panes it opens start from.
    env: crate::env::Environment,
}

/// What a client's terminal showed: the end of its output, and whether it
/// drew the session's tab bar, which a later screen can leave out of that
/// end.
#[derive(Default)]
struct Screen {
    tail: Vec<u8>,
    drew_session: bool,
}

/// How much of the client's terminal output a failure reports.
const SCREEN_TAIL: usize = 4096;

impl Isolated {
    fn start() -> Option<Self> {
        let installed = std::process::Command::new(Tool::Zellij.program())
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if !installed {
            eprintln!("skipping: zellij is not installed");
            return None;
        }
        let dir = tempfile::Builder::new()
            .prefix("z")
            .tempdir_in("/tmp")
            .unwrap();
        let config = dir.path().join(".config/zellij");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("config.kdl"),
            "show_startup_tips false\nshow_release_notes false\nsession_serialization false\n",
        )
        .unwrap();
        crate::test_support::decline_zellij_setup(dir.path());
        Self::share_home(dir.path());
        // Named after its directory, so no other server shares the name.
        let session = dir.path().file_name().unwrap().to_str().unwrap().to_owned();
        let started = Self::zellij_in(dir.path())
            .args(["attach", "--create-background", &session])
            .output()
            .unwrap();
        assert!(started.status.success(), "{}", printed(&started));
        let screen = Arc::default();
        let client = Self::client(dir.path(), &session, Arc::clone(&screen));
        let zellij = Zellij {
            socket_dir: Some(dir.path().join("s")),
        };
        Some(Self {
            dir,
            zellij,
            session,
            client,
            screen,
            env: crate::env::Environment::default(),
        })
    }

    /// Give the `zellij` commands Shoal runs the session's home: Zellij
    /// 0.46 finds a session's socket by its name in an index under the
    /// home's cache directory.
    fn share_home(dir: &Path) {
        // SAFETY: nextest runs each test in a process of its own, and the
        // test reads no environment on another thread while it starts.
        unsafe {
            std::env::set_var("HOME", dir);
            std::env::remove_var("XDG_CACHE_HOME");
        }
    }

    /// `zellij` with the session's environment, which is every pane's.
    fn zellij_in(dir: &Path) -> std::process::Command {
        let mut command = std::process::Command::new(Tool::Zellij.program());
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", dir)
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .env(SOCKET_DIR_VAR, dir.join("s"))
            .current_dir(dir)
            .stdin(Stdio::null());
        command
    }

    /// A client attached to `session` on a terminal of its own, whose
    /// output a thread drains into `screen`.
    fn client(dir: &Path, session: &str, screen: Arc<Mutex<Screen>>) -> std::process::Child {
        let (mut master, mut slave) = (-1, -1);
        let mut size = libc::winsize {
            ws_row: 40,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty initializes both descriptors, which the files own.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                // macOS takes the size mutably and Linux does not.
                &raw mut size,
            )
        };
        assert_eq!(opened, 0);
        let master = unsafe { std::fs::File::from_raw_fd(master) };
        let slave = unsafe { std::fs::File::from_raw_fd(slave) };
        let mut attach = Self::zellij_in(dir);
        attach
            .args(["attach", session])
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave);
        // SAFETY: setsid and the terminal ioctl are async-signal-safe.
        unsafe {
            attach.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let client = attach.spawn().unwrap();
        let tab_bar = format!("({session})").into_bytes();
        std::thread::spawn(move || {
            let mut master = master;
            let mut read = [0; 4096];
            while let Ok(count @ 1..) = master.read(&mut read) {
                let mut screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
                screen.show(&read[..count], &tab_bar);
            }
        });
        client
    }

    fn cwd(&self) -> &Path {
        self.dir.path()
    }

    fn shell<'a>(&'a self, command: &'a [String]) -> Shell<'a> {
        Shell {
            label: "placed",
            cwd: self.cwd(),
            focus: false,
            command,
            env: &self.env,
        }
    }

    /// Wait until the client shows the session, which Zellij's tabs need:
    /// a tab opened before the client's terminal attaches finds no room for
    /// its pane, and Zellij drops it. Zellij lists a client before then, so
    /// the client's tab bar, which names the session, tells it shows it.
    /// Under load Zellij can tell a client attaching that the session is
    /// missing, and the client exits: another one attaches instead.
    async fn shown(&mut self) {
        for _ in 0..600 {
            if self
                .screen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .drew_session
            {
                return;
            }
            if let Some(status) = self.client.try_wait().unwrap() {
                eprintln!(
                    "the client of {} exited: {status}; it showed:\n{}",
                    self.session,
                    self.client_screen()
                );
                self.client =
                    Self::client(self.dir.path(), &self.session, Arc::clone(&self.screen));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no client attached to {}", self.session);
    }

    /// What Zellij shows of the session: its client, its listing, its
    /// socket, its server and Zellij's log.
    fn report(&mut self) -> String {
        let client = self.client_state();
        format!(
            "session {}\nclient: {}\nclient screen:\n{}\nlist-sessions: {}\nsockets: {:?}\nprocesses:\n{}\nzellij log:\n{}",
            self.session,
            client,
            self.client_screen(),
            self.listed(),
            walkdir(&self.dir.path().join("s")),
            self.processes(),
            zellij_log(),
        )
    }

    /// Whether the client still runs, or how it exited.
    fn client_state(&mut self) -> String {
        match self.client.try_wait() {
            Ok(Some(status)) => format!("exited: {status}"),
            Ok(None) => "running".to_owned(),
            Err(error) => error.to_string(),
        }
    }

    /// The text at the end of what the client's terminal showed.
    fn client_screen(&self) -> String {
        let screen = self.screen.lock().unwrap_or_else(PoisonError::into_inner);
        without_escapes(&String::from_utf8_lossy(&screen.tail))
    }

    /// What `zellij list-sessions` prints in the session's socket directory.
    fn listed(&self) -> String {
        Self::zellij_in(self.dir.path())
            .args(["list-sessions", "--no-formatting"])
            .output()
            .map_or_else(
                |error| error.to_string(),
                |output| printed(&output).to_string(),
            )
    }

    /// The processes naming the session or its directory, with their
    /// parents and states.
    fn processes(&self) -> String {
        let listed = std::process::Command::new("ps")
            .args(["-A", "-o", "pid=,ppid=,stat=,etime=,args="])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_else(|error| error.to_string());
        let dir = self.dir.path().to_string_lossy();
        listed
            .lines()
            .filter(|line| line.contains(dir.as_ref()) || line.contains(&self.session))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Screen {
    /// Add `output` to the end of the screen, noting whether the screen
    /// drew `tab_bar`, the session's name as its tab bar shows it.
    fn show(&mut self, output: &[u8], tab_bar: &[u8]) {
        let seen = self.tail.len().saturating_sub(tab_bar.len());
        self.tail.extend_from_slice(output);
        self.drew_session |= self.tail[seen..]
            .windows(tab_bar.len())
            .any(|window| window == tab_bar);
        let excess = self.tail.len().saturating_sub(SCREEN_TAIL);
        self.tail.drain(..excess);
    }
}

impl Drop for Isolated {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("{}", self.report());
        }
        let _ = self.client.kill();
        let _ = self.client.wait();
        let _ = Self::zellij_in(self.dir.path())
            .args(["kill-all-sessions", "--yes"])
            .output();
    }
}

#[tokio::test]
async fn closing_a_pane_leaves_the_others_and_stale_instances_close_nothing() {
    let Some(mut server) = Isolated::start() else {
        return;
    };
    server.shown().await;
    let zellij = &server.zellij;
    zellij.ensure_supported().await.unwrap();
    let command = ["sleep".to_owned(), "600".into()];
    let opened = zellij
        .open_tab(&server.session, &server.shell(&command))
        .await
        .unwrap();
    assert_eq!(Some(opened.socket_dir.as_path()), zellij.socket_dir());
    let place = PaneRef {
        session: &opened.session,
        pane: &opened.pane,
    };
    let split = zellij
        .open_split(place, &server.shell(&command))
        .await
        .unwrap();
    let pane = open_pane(zellij, place, Some(&opened.instance)).await;
    assert_eq!(pane.tab_name, "placed");
    let panes = zellij.panes(&server.session).await.unwrap();
    assert_eq!(
        panes.len(),
        3,
        "the user's pane, the tab's and its split: {panes:?}; {}",
        what_zellij_lists(zellij, &server.session).await
    );

    zellij.close(place, Some("1:1")).await.unwrap();
    zellij.close(place, None).await.unwrap();
    open_pane(zellij, place, None).await;

    zellij.close(place, Some(&opened.instance)).await.unwrap();
    wait_until_gone(zellij, place).await;
    let split = PaneRef {
        session: &split.session,
        pane: &split.pane,
    };
    open_pane(zellij, split, None).await;
    let panes = zellij.panes(&server.session).await.unwrap();
    assert_eq!(
        panes.len(),
        2,
        "{panes:?}; {}",
        what_zellij_lists(zellij, &server.session).await
    );
    zellij.close(place, Some(&opened.instance)).await.unwrap();
}

#[tokio::test]
async fn panes_stay_listed_while_tabs_close() {
    let Some(mut server) = Isolated::start() else {
        return;
    };
    server.shown().await;
    let zellij = &server.zellij;
    let command = ["sleep".to_owned(), "600".into()];
    let mut tabs = Vec::new();
    for _ in 0..8 {
        let shell = server.shell(&command);
        tabs.push(zellij.open_tab(&server.session, &shell).await.unwrap());
    }
    let closed = std::sync::atomic::AtomicBool::new(false);
    let closing = async {
        for tab in &tabs {
            let place = PaneRef {
                session: &tab.session,
                pane: &tab.pane,
            };
            zellij.close(place, Some(&tab.instance)).await.unwrap();
        }
        closed.store(true, std::sync::atomic::Ordering::Relaxed);
    };
    let listing = async {
        while !closed.load(std::sync::atomic::Ordering::Relaxed) {
            let panes = zellij.panes(&server.session).await.unwrap();
            assert!(
                panes.iter().any(|pane| pane.id == "terminal_0"),
                "the user's pane is missing from {panes:?}"
            );
        }
    };
    tokio::join!(closing, listing);
    assert_eq!(zellij.panes(&server.session).await.unwrap().len(), 1);
}

#[tokio::test]
async fn typed_text_reaches_the_shell_as_it_is() {
    let Some(mut server) = Isolated::start() else {
        return;
    };
    server.shown().await;
    let zellij = &server.zellij;
    let opened = zellij
        .open_tab(&server.session, &server.shell(&[]))
        .await
        .unwrap();
    let place = PaneRef {
        session: &opened.session,
        pane: &opened.pane,
    };
    let instance = opened.instance.as_str();
    let marker = server.cwd().join("typed");
    let typed = |text: &str| format!("printf '%s;' '{text}' >> {};\r", marker.display());
    // Text for a pane under its ID on another server instance goes nowhere.
    assert!(zellij.write(place, "1:1", &typed("stale")).await.is_err());
    zellij
        .write(place, instance, &typed("-as typed"))
        .await
        .unwrap();
    wait_for_file(&marker, ";").await;
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "-as typed;");
    let screen = zellij.capture(place, instance, 50).await.unwrap();
    assert!(screen.contains("-as typed"), "{screen}");
    assert!(zellij.capture(place, "1:1", 50).await.is_err());
}

#[tokio::test]
async fn a_place_recorded_without_its_directory_reaches_its_server() {
    let Some(server) = Isolated::start() else {
        return;
    };
    let recorded = Zellij::recorded(&BTreeMap::new());
    assert_eq!(recorded.socket_dir(), None);
    let reached = recorded.reaching(&server.session).await.unwrap();
    let dir = reached.socket_dir().unwrap();
    assert!(
        same_dir(dir, server.dir.path().join("s").as_path()),
        "{dir:?}"
    );
    // A new session lists its background plugins before it lays out its
    // first tab, whose pane is the user's.
    reached
        .new_pane(&server.session, |pane| pane.id == "terminal_0")
        .await
        .unwrap();
}

/// A listing Zellij reports missing is asked again only while the server
/// runs, the recorded instance where there is one: a session restarted
/// meanwhile numbers its panes afresh.
#[tokio::test]
async fn a_listing_is_asked_again_only_on_the_recorded_instance() {
    let Some(server) = Isolated::start() else {
        return;
    };
    let session = server.session.as_str();
    let (instance, _) = server.zellij.instance(session).await.unwrap().unwrap();
    assert!(server.zellij.runs(session, Some(&instance)).await.unwrap());
    assert!(server.zellij.runs(session, None).await.unwrap());
    assert!(!server.zellij.runs(session, Some("1:0")).await.unwrap());
    assert!(!server.zellij.runs("ended", None).await.unwrap());
}

#[tokio::test]
async fn a_session_left_with_no_pane_ends() {
    let Some(mut server) = Isolated::start() else {
        return;
    };
    server.shown().await;
    let zellij = &server.zellij;
    let (instance, _) = zellij.instance(&server.session).await.unwrap().unwrap();
    let only = PaneRef {
        session: &server.session,
        pane: "terminal_0",
    };
    zellij.close(only, Some(&instance)).await.unwrap();
    for _ in 0..600 {
        if zellij.instance(&server.session).await.unwrap().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{} never ended", server.session);
}

/// The pane `place`, which is open on `instance`, or any instance without
/// one; failing, what Zellij lists then tells why it was not found.
async fn open_pane(zellij: &Zellij, place: PaneRef<'_>, instance: Option<&str>) -> Pane {
    if let Some(pane) = zellij.pane(place, instance).await.unwrap() {
        return pane;
    }
    panic!(
        "{} is not open on {instance:?}; {}",
        place.pane,
        what_zellij_lists(zellij, place.session).await
    );
}

/// The server of `session` and what Zellij prints listing its panes, as
/// the reason for a failed assertion.
async fn what_zellij_lists(zellij: &Zellij, session: &str) -> String {
    let instance = zellij.instance(session).await;
    let mut list = zellij.action(session);
    list.args(["list-panes", "--all", "--json"]);
    let listed = Run::new(list).timeout(TIMEOUT).capture().await.map_or_else(
        |error| error.to_string(),
        |output| printed(&output).to_string(),
    );
    format!("the server is {instance:?} and Zellij lists {listed}")
}

/// `text` without its terminal escape sequences.
fn without_escapes(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        if char != '\x1b' {
            plain.push(char);
            continue;
        }
        for char in chars.by_ref() {
            if char.is_ascii_alphabetic() || char == '\x07' {
                break;
            }
        }
    }
    plain
}

/// The end of Zellij's log, which every session of this user writes.
fn zellij_log() -> String {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let file = format!("zellij-{uid}/zellij-log/zellij.log");
    [PathBuf::from("/tmp"), std::env::temp_dir()]
        .iter()
        .find_map(|dir| std::fs::read_to_string(dir.join(&file)).ok())
        .map_or_else(|| "none".to_owned(), |log| last_lines(&log, 60))
}

/// Every path under `dir`.
fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            let below = walkdir(&path);
            std::iter::once(path).chain(below)
        })
        .collect()
}

/// Wait until `place` is gone; the limit is only a hang guard.
async fn wait_until_gone(zellij: &Zellij, place: PaneRef<'_>) {
    for _ in 0..600 {
        if zellij.pane(place, None).await.unwrap().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{} never closed", place.pane);
}

/// Wait until `path` holds text ending in `end`, as a shell in a pane writes
/// it; the limit is only a hang guard.
async fn wait_for_file(path: &Path, end: &str) {
    for _ in 0..600 {
        if std::fs::read_to_string(path).is_ok_and(|written| written.ends_with(end)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{} never ended in {end}", path.display());
}
