use super::*;

pub(crate) struct Fixture(Base);

impl std::ops::Deref for Fixture {
    type Target = Base;

    fn deref(&self) -> &Base {
        &self.0
    }
}

impl std::ops::DerefMut for Fixture {
    fn deref_mut(&mut self) -> &mut Base {
        &mut self.0
    }
}

/// A root key, so a test's config, tables included, follows it unchanged.
pub(crate) const NO_GRACE: &str = "cleanup.grace_minutes = 0\n";

pub(crate) const UNSETTLED: &str = "alerts.settle_seconds = 0\n";

/// The scripted forges serve Forgejo's API without answering which forge
/// they serve.
pub(crate) const FORGEJO_HOST: &str = "machine.forges.\"forge.example\".type = \"forgejo\"\n";

/// Whether `message` says that another removal of the space, such as the
/// daemon's deleted-worktree cleanup, is under way or has finished.
fn names_a_removal(message: &str) -> bool {
    ["being removed", "was removed", "no longer exists"]
        .iter()
        .any(|removal| message.contains(removal))
}

/// A long-running command whose environment stays readable once launchd adopts
/// it. macOS hides an orphaned `sleep`'s environment, which fails concurrent
/// tests' setup verification.
pub(crate) const READABLE_SLEEP: [&str; 3] = ["python3", "-c", "import time; time.sleep(60)"];

impl Fixture {
    pub(crate) fn new() -> Self {
        Self::with_config(None)
    }

    /// The daemon reads its records only as it starts.
    pub(crate) fn put_registration(&mut self, id: &str, mut registration: Value) {
        registration["space_id"] = Value::from(id);
        let space = serde_json::from_value(Value::from(id)).unwrap();
        let key = shoal_store::Key::new(id);
        self.edit_database(|db| {
            shoal_store::kinds::put_moved(&db, "pr_cleanup", &key, Some(&space), &registration)
                .unwrap();
        });
    }

    pub(crate) fn with_config(config: Option<&str>) -> Self {
        Self::with_tools(config, false)
    }

    pub(crate) fn with_tools(config: Option<&str>, fake_sim: bool) -> Self {
        let root = support::fixture::home();
        support::zmx::prepare_ownership_lock(root.path());
        if fake_sim {
            let script = root.path().join("bin/xcrun");
            install_test_script(
                &script,
                include_str!("../../../crates/shoal-leases/tests/fixtures/simctl.py"),
            );
        }
        let config = format!(
            "{NO_GRACE}{UNSETTLED}{FORGEJO_HOST}{}",
            config.unwrap_or_default()
        );
        Self(Base::start(
            root,
            &config,
            "repo with ' quotes & $literal",
            &[("tracked", "committed\n"), (".gitignore", "ignored/\n")],
        ))
    }

    pub(crate) fn acknowledge(&self, workspace: &str) -> Value {
        let space = self.id(workspace);
        self.request(serde_json::json!({"set_pr":{"space":space,"clear":false}}))
    }

    pub(crate) fn request_with_id(&self, id: u64, method: Value) -> Value {
        let protocol = self.protocol();
        self.raw_request(protocol, id, method)
    }

    pub(crate) fn protocol(&self) -> u64 {
        support::daemon_client::protocol(self.root.path())
    }

    pub(crate) fn raw_request(&self, protocol: u64, id: u64, method: Value) -> Value {
        support::daemon_client::exchange(
            self.root.path(),
            &serde_json::json!({"protocol": protocol, "id": id, "method": method}),
        )
    }

    pub(crate) fn connector(&self) -> shoal_client::connection::Connector {
        let state = self.root.path().join("state");
        shoal_client::connection::Connector {
            paths: shoal_protocol::paths::Paths {
                home: self.root.path().into(),
                config_home: self.root.path().join(".config"),
                socket: state.join("daemon.sock"),
                state,
            },
            scope: None,
        }
    }

    pub(crate) fn save_local_config(&self, repository: &str, file: &Path) -> Value {
        let path = PathBuf::from(
            self.ok(&["repo", "config", repository])["path"]
                .as_str()
                .unwrap(),
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(file, &path).unwrap();
        self.ok(&["repo", "config", repository])
    }

    pub(crate) fn clear_local_config(&self, repository: &str) -> Value {
        let shown = self.ok(&["repo", "config", repository]);
        let path = Path::new(shown["path"].as_str().unwrap());
        if path.exists() {
            fs::remove_file(path).unwrap();
        }
        self.ok(&["repo", "config", repository])
    }

    pub(crate) fn chat_at(&self, repository: &Value, name: &str, origin: Value) {
        let launched = self.request(serde_json::json!({"launch": {"launch": {
            "repository": repository["id"], "chat": true, "name": name, "agent": "claude",
            "here": true,
        }}}));
        assert!(launched.get("error").is_none(), "{launched}");
        if origin["owned"] == true {
            let chat = self.id(name);
            let recorded = self.request(serde_json::json!({"record_owned_place": {
                "workspace": chat, "origin": origin,
            }}));
            assert!(recorded.get("error").is_none(), "{recorded}");
        }
    }

    pub(crate) fn rename_branch(&self, workspace: &str, branch: &str) -> Value {
        let workspace = self.id(workspace);
        self.request(serde_json::json!({"rename_branch":{"workspace":workspace,"branch":branch}}))
    }

    pub(crate) fn add_github_origin(&self) {
        git(
            &self.repo,
            &["remote", "add", "origin", "git@github.com:team/project.git"],
        );
        git(
            &self.repo,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
    }

    pub(crate) fn script_github(&self, responses: &serde_json::Map<String, Value>) {
        support::forge::respond(self.root.path(), &Value::from(responses.clone()));
    }

    /// A workspace on the new branch `name`, ready, whose space's agent
    /// has ended, as every space but the user's has an agent.
    pub(crate) fn add(&self, name: &str) -> Value {
        self.started(&[self.repo.to_str().unwrap(), "--branch", name])
    }

    pub(crate) fn queued(&self, name: &str) -> String {
        let entries = support::queued_entries(self.ok(&["queue"]));
        let entry = (entries.as_array().unwrap().iter()).find(|entry| entry["name"] == name);
        entry.map_or_else(
            || name.to_owned(),
            |entry| entry["id"].as_str().unwrap().to_owned(),
        )
    }

    pub(crate) fn shoal_dir(&self) -> PathBuf {
        fs::canonicalize(self.root.path().join("shoal")).unwrap()
    }

    pub(crate) fn interactive(&self, args: &[&str], answer: &str) -> (Output, String) {
        self.interactive_command(self.command().args(args), answer)
    }

    /// Starts a workspace on the branch `name` whose setup fails, which
    /// leaves it failed, and answers with its path. The repository's config
    /// is as it was again afterwards.
    pub(crate) fn start_failing(&self, name: &str) -> PathBuf {
        let kept = fs::read_to_string(self.repo.join(".shoal.toml")).unwrap_or_default();
        install_test_script(self.repo.join("fail-setup"), "#!/bin/sh\nexit 1\n");
        let failing = format!("{kept}\n[setup]\ncommand = 'fail-setup'\n");
        commit_resource_config(&self.repo, &failing);
        let args = [self.repo.to_str().unwrap(), "--branch", name];
        let output = self.run(&support::fixture::stub_start(&args));
        commit_resource_config(&self.repo, &kept);
        assert!(!output.status.success(), "{}", printed(&output));
        let failed = self.space(&self.id(name));
        assert_eq!(failed["state"], "failed", "{failed}");
        PathBuf::from(failed["path"].as_str().unwrap())
    }

    /// Removes `workspace`, whose directory the test deleted. The daemon may
    /// notice the deletion and remove it first, after which its name finds
    /// nothing, so this takes the record `add` answered with.
    pub(crate) fn remove_deleted(&self, workspace: &Value) {
        let id = workspace["id"].as_str().unwrap();
        let output = self.run(&["rm", "--wait", id, "--yes"]);
        if !output.status.success() {
            let refusal = String::from_utf8_lossy(&output.stderr);
            assert!(names_a_removal(&refusal), "{}", printed(&output));
        }
        let removed = self.wait_space_removed(id);
        assert_eq!(removed["cause"], "missing_directory", "{removed}");
    }

    /// The event that records the removal of the space `id`, whoever removed
    /// it, once `shoal list` no longer has the space.
    pub(crate) fn wait_space_removed(&self, id: &str) -> Value {
        let removed = wait_for("the space's removal", || {
            (super::chats::journal(self).into_iter())
                .find(|event| event["kind"] == "removed" && event["space_id"] == id)
        });
        let listed = self.ok(&["list", "--hidden"]);
        let mut spaces = listed.as_array().unwrap().iter();
        assert!(spaces.all(|space| space["id"] != id), "{listed}");
        removed
    }

    pub(crate) fn assert_refused_before_prompting(&self, args: &[&str], refusal: &str) {
        install_test_script(self.root.path().join("bin/codex"), "#!/bin/sh\n");
        let picked = self.root.path().join("picked");
        install_test_script(
            self.root.path().join("bin/fzf"),
            "#!/bin/sh\ncat > \"$HOME/picked\"\nexit 130\n",
        );
        let (output, transcript) = self.interactive(args, "");
        assert!(!output.status.success(), "{args:?}: {transcript}");
        assert!(transcript.contains(refusal), "{args:?}: {transcript}");
        assert!(!picked.exists(), "{args:?} asked a picker: {transcript}");
    }

    pub(crate) fn interactive_command(
        &self,
        command: &mut Command,
        answer: &str,
    ) -> (Output, String) {
        self.terminal_command(command, answer, false)
    }

    pub(crate) fn terminal_command(
        &self,
        command: &mut Command,
        answer: &str,
        terminal_stdout: bool,
    ) -> (Output, String) {
        command.env("PATH", self.interactive_path());
        prompt::answer(
            command,
            answer,
            prompt::AnswerOptions {
                controlling_terminal: true,
                kill_on_timeout: true,
                terminal_stdout,
            },
        )
    }

    pub(crate) fn pick(&self, args: &[&str], choice: &str, answer: &str) -> (Output, String) {
        self.pick_in(self.root.path(), args, choice, answer)
    }

    pub(crate) fn pick_in(
        &self,
        cwd: &Path,
        args: &[&str],
        choice: &str,
        answer: &str,
    ) -> (Output, String) {
        let bin = self.root.path().join("bin");
        let fzf = bin.join("fzf");
        install_test_script(
            &fzf,
            "#!/bin/sh\ncat > \"$SHOAL_TEST_PICK_INPUT\"\ncase \"$*\" in *--expect=*) printf '\\n';; esac\nawk -F '\\t' -v ids=\" $SHOAL_TEST_PICK_ID \" 'index(ids, \" \" $1 \" \") { print }' \"$SHOAL_TEST_PICK_INPUT\"\n",
        );
        let rows = self.root.path().join("picker-rows");
        let _ = fs::remove_file(&rows);
        let (output, _) = self.terminal_command(
            self.command()
                .current_dir(cwd)
                .env("SHOAL_TEST_PICK_INPUT", &rows)
                .env("SHOAL_TEST_PICK_ID", choice)
                .args(args),
            answer,
            matches!(args.first(), Some(&"approvals" | &"thread")),
        );
        (output, fs::read_to_string(&rows).unwrap_or_default())
    }

    pub(crate) fn save_stopped_command(&mut self, workspace: &Value) {
        let space = workspace["id"].as_str().unwrap();
        self.edit_database(|mut db| {
            shoal_agents::saved_agents::seeds::command_into(
                &mut db,
                &space.into(),
                // An execution saves in one space only.
                &format!("saved-{space}").into(),
                &["true"],
            )
            .unwrap();
        });
    }

    /// Interactive commands open pickers for whatever agents and fzf they find,
    /// so they see only the fixture's `bin`, the runner's Git, and system
    /// directories.
    pub(crate) fn interactive_path(&self) -> String {
        let tools = self.root.path().join("runner-bin");
        if !tools.exists() {
            fs::create_dir(&tools).unwrap();
            link_runner_program(&tools, "git");
            install_test_script(tools.join("zmx"), PASSTHROUGH_ZMX);
        }
        format!(
            "{}:{}:{}",
            self.root.path().join("bin").display(),
            tools.display(),
            self.system_path()
        )
    }

    /// Setup copies ignored files with the runner's Git.
    pub(crate) fn restricted_path(&self, bin: &Path) -> String {
        let tools = self.root.path().join("git-bin");
        if !tools.exists() {
            fs::create_dir(&tools).unwrap();
            link_runner_program(&tools, "git");
        }
        format!(
            "{}:{}:{}",
            bin.display(),
            tools.display(),
            self.system_path()
        )
    }

    /// `/usr/bin` and `/bin` without the programs fixtures stand in for.
    /// Distributions package some of them there, as Fedora does fzf, so a
    /// directory holding one is replaced by links to the rest of its programs.
    pub(crate) fn system_path(&self) -> String {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut seen = Vec::new();
        for dir in ["/usr/bin", "/bin"] {
            let dir = Path::new(dir);
            // Merged-/usr systems link /bin to /usr/bin.
            let canonical = fs::canonicalize(dir).unwrap();
            if seen.contains(&canonical) {
                continue;
            }
            seen.push(canonical);
            if !FIXTURE_PROGRAMS
                .iter()
                .any(|program| dir.join(program).exists())
            {
                dirs.push(dir.to_owned());
                continue;
            }
            let mirror = self
                .root
                .path()
                .join("system")
                .join(dir.strip_prefix("/").unwrap());
            if !mirror.exists() {
                link_programs_except_fixture_ones(dir, &mirror);
            }
            dirs.push(mirror);
        }
        std::env::join_paths(dirs).unwrap().into_string().unwrap()
    }
}

fn link_programs_except_fixture_ones(dir: &Path, mirror: &Path) {
    fs::create_dir_all(mirror).unwrap();
    for entry in fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name();
        if !FIXTURE_PROGRAMS.iter().any(|program| name == *program) {
            std::os::unix::fs::symlink(dir.join(&name), mirror.join(&name)).unwrap();
        }
    }
}

/// The runner's own programs must not answer in place of these fakes.
const FIXTURE_PROGRAMS: &[&str] = &[
    "fzf", "claude", "codex", "opencode", "pi", "grok", "happy", "zmx",
];

pub(crate) fn link_runner_program(tools: &Path, program: &str) {
    let path = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(program))
        .find(|path| {
            path.metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| panic!("{program} is not on PATH"));
    std::os::unix::fs::symlink(path, tools.join(program)).unwrap();
}

pub(crate) const UNLIMITED_AGENTS: &str = "machine.max_heavy_agents = 1000\n";

pub(crate) fn lines(
    stream: impl std::io::Read + Send + 'static,
) -> std::sync::mpsc::Receiver<String> {
    let (send, receive) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for line in std::io::BufRead::lines(std::io::BufReader::new(stream)).map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    receive
}

pub(crate) fn commit_resource_config(repo: &Path, config: &str) {
    fs::write(repo.join(".shoal.toml"), config).unwrap();
    git(repo, &["add", "."]);
    git_with_identity(repo, &["commit", "-m", "resources"]);
}

pub(crate) fn upstream_remote(fixture: &Fixture) -> PathBuf {
    let branch = git(&fixture.repo, &["branch", "--show-current"]);
    let branch = branch.trim_end_matches('\n');
    let remote = fixture.root.path().join("origin.git");
    git(
        &fixture.repo,
        &[
            "clone",
            "--bare",
            fixture.repo.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );
    git(
        &fixture.repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&fixture.repo, &["fetch", "origin"]);
    git(
        &fixture.repo,
        &[
            "branch",
            &format!("--set-upstream-to=origin/{branch}"),
            branch,
        ],
    );
    let author = fixture.root.path().join("author");
    git(
        &fixture.repo,
        &["clone", remote.to_str().unwrap(), author.to_str().unwrap()],
    );
    fs::write(author.join("upstream"), "from remote\n").unwrap();
    git(&author, &["add", "upstream"]);
    git_with_identity(&author, &["commit", "-m", "upstream change"]);
    git(&author, &["push", "origin", branch]);
    author
}

pub(crate) const SLEEPING_AGENT: &str =
    "[agents.profiles.pi]\ncommand = ['sh', '-c', 'echo agent ran; exec sleep 600']\n";

pub(crate) fn sessions(fixture: &Fixture, workspace: &str) -> Vec<String> {
    fixture.section(&fixture.id(workspace), "sessions")["terminal_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|session| session["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

pub(crate) fn executions(fixture: &Fixture, workspace: &str) -> usize {
    fixture.section(&fixture.id(workspace), "usage")["executions"]
        .as_array()
        .unwrap()
        .len()
}

pub(crate) const AGENT_RUNNING: &str = "setup to finish with the agent running";

pub(crate) fn wait_for_agent(fixture: &Fixture, workspace: &str) {
    wait_until(AGENT_RUNNING, || agent_running(fixture, workspace));
}

/// Setup runs as an execution of its own, which a status that says setup
/// finished can still list, while the add worker of a place a terminal host
/// opened keeps the workspace `updating`; only the agent's name tells the
/// agent's execution apart.
pub(crate) fn agent_running(fixture: &Fixture, workspace: &str) -> bool {
    if !fixture
        .ok(&["list"])
        .as_array()
        .unwrap()
        .iter()
        .any(|listed| listed["name"] == workspace)
    {
        return false;
    }
    let id = fixture.id(workspace);
    fixture.overview(&id)["fields"]["worktree"]["setup"]["state"] == "finished"
        && fixture.section(&id, "usage")["executions"]
            .as_array()
            .is_some_and(|runs| runs.len() == 1 && runs[0]["agent"] == "pi")
}

pub(crate) fn wait_registered_execution(fixture: &Fixture, workspace: &str) -> Value {
    let workspace = fixture.id(workspace);
    wait_for("registered execution with a child", || {
        let inspection = fixture.section(&workspace, "usage");
        inspection["executions"]
            .as_array()
            .unwrap()
            .first()
            .filter(|execution| !execution["child"].is_null())
            .cloned()
    })
}

pub(crate) fn commit_file(path: &Path, file: &str, contents: &str) {
    fs::write(path.join(file), contents).unwrap();
    git(path, &["add", file]);
    git_with_identity(path, &["commit", "-m", file]);
}

/// An orphan's zombie counts as ended, since a container's init may never
/// reap it.
pub(crate) fn process_running(pid: u32) -> bool {
    let output = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    let status = String::from_utf8_lossy(&output.stdout);
    !(status.trim().is_empty() || status.trim().starts_with('Z'))
}

pub(crate) fn scoped_hook(
    fixture: &Fixture,
    workspace: &str,
    command: &str,
    input: Value,
) -> String {
    let workspace = fixture.id(workspace);
    let mut child = fixture
        .command()
        .args(["run", "--workspace", &workspace, "--"])
        .args([support::shoal_binary(), "internal", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{command}: {}", printed(&output));
    String::from_utf8(output.stdout).unwrap()
}

/// The names of the spaces whose agents `resumed`, what `shoal resume`
/// printed, queued to restore, in order.
pub(crate) fn restored_names(resumed: &Value) -> Vec<String> {
    let queued = resumed["queued"].as_array().unwrap().iter();
    let mut names: Vec<_> = queued
        .map(|entry| entry["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort_unstable();
    names
}

pub(crate) fn scoped_command(fixture: &Fixture, workspace: &str, args: &[&str]) -> Output {
    let workspace = fixture.id(workspace);
    let mut command = fixture.command();
    command.args([
        "run",
        "--workspace",
        &workspace,
        "--",
        support::shoal_binary(),
        "--json",
    ]);
    fixture.output(command.args(args))
}

pub(crate) fn ask(fixture: &Fixture, workspace: &str, name: &str, post: &[&str]) -> Value {
    let opened = scoped_command(fixture, workspace, &["thread", "open", name]);
    assert!(opened.status.success(), "{}", printed(&opened));
    let opened: Value = serde_json::from_slice(&opened.stdout).unwrap();
    let number = opened["selector"].as_str().unwrap().to_owned();
    let posted = scoped_command(fixture, workspace, &[&["send", &number][..], post].concat());
    assert!(posted.status.success(), "{}", printed(&posted));
    serde_json::from_slice(&posted.stdout).unwrap()
}

pub(crate) fn set_repository_toml(fixture: &Fixture, text: &str) {
    let config = fixture.root.path().join("repository.toml");
    fs::write(&config, text).unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &config);
}

/// Agent launches need their executables on PATH: interactive commands limit
/// theirs to the fixture's `bin`, and the daemon, which checks a launch's
/// agents before it starts, has that `bin` but not a test's own stubs.
pub(crate) fn install_fake_agents(fixture: &Fixture, agents: &[&str]) {
    for agent in agents {
        install_test_script(fixture.root.path().join("bin").join(agent), "#!/bin/sh\n");
    }
}
