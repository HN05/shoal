use super::*;

pub(crate) struct Launch {
    name: &'static str,
    agent: Option<&'static str>,
    child: Child,
    stderr: PathBuf,
    marker: PathBuf,
}

impl Launch {
    fn spawn(
        fixture: &Fixture,
        name: &'static str,
        agent: Option<&'static str>,
        args: &[&str],
        marker: PathBuf,
    ) -> Self {
        let stderr = fixture.root.path().join(format!("{name}.stderr"));
        let child = fixture
            .command()
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&stderr).unwrap())
            .spawn()
            .unwrap();
        Self {
            name,
            agent,
            child,
            stderr,
            marker,
        }
    }

    pub(crate) fn agent_and_command(
        fixture: &Fixture,
        workspace: &str,
        path: &Path,
        script: &str,
    ) -> [Self; 2] {
        let mut launches = [
            Self::spawn(
                fixture,
                "agent",
                Some("claude"),
                &["start", "--in", workspace, "--here", "--agent", "claude"],
                path.join("agent-started"),
            ),
            Self::spawn(
                fixture,
                "command",
                None,
                &["run", "--workspace", workspace, "--", "sh", "-c", script],
                path.join("command-started"),
            ),
        ];
        Self::wait_started(fixture, workspace, &mut launches);
        launches
    }

    /// A restart or removal of the workspace acts on what the daemon records,
    /// so the wait also needs each execution recorded with its child.
    fn wait_started(fixture: &Fixture, workspace: &str, launches: &mut [Self]) {
        let mut executions = Value::Null;
        let started = try_wait_for(|| {
            if launches.iter_mut().any(|launch| launch.exited().is_some()) {
                return Some(false);
            }
            executions = fixture.section(workspace, "usage")["executions"].clone();
            launches
                .iter()
                .all(|launch| launch.started(&executions))
                .then_some(true)
        });
        if started == Some(true) {
            return;
        }
        let report: Vec<_> = launches
            .iter_mut()
            .map(|launch| launch.report(&executions))
            .collect();
        for launch in launches {
            let _ = launch.child.kill();
        }
        panic!(
            "executions did not start; recorded: {executions}\n{}",
            report.join("\n")
        );
    }

    fn started(&self, executions: &Value) -> bool {
        self.recorded(executions) && self.marker.exists()
    }

    fn recorded(&self, executions: &Value) -> bool {
        executions.as_array().is_some_and(|executions| {
            executions.iter().any(|execution| {
                execution.get("agent").and_then(Value::as_str) == self.agent
                    && !execution["child"].is_null()
            })
        })
    }

    pub(crate) fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().unwrap()
    }

    fn report(&mut self, executions: &Value) -> String {
        let exit = match self.exited() {
            Some(status) => format!("exited with {status}"),
            None => "still running".to_owned(),
        };
        format!(
            "{}: recorded {}, marker {}, {exit}; stderr:\n{}",
            self.name,
            self.recorded(executions),
            self.marker.exists(),
            self.printed(),
        )
    }

    pub(crate) fn printed(&self) -> String {
        fs::read_to_string(&self.stderr).unwrap_or_default()
    }

    pub(crate) fn wait_exited(&mut self) -> std::process::ExitStatus {
        try_wait_for(|| self.exited()).unwrap_or_else(|| {
            let _ = self.child.kill();
            panic!("{} did not exit; stderr:\n{}", self.name, self.printed())
        })
    }
}
