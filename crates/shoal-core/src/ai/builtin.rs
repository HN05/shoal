use std::{collections::BTreeMap, ffi::OsString, path::Path};

use anyhow::Result;

use super::{InstructionsFile, IntegrationKind, SkillDirectory, Transport};
use crate::{
    named_commands::Commands,
    reviews::output::{self, ResultFormat},
};

pub struct Provider {
    pub name: &'static str,
    pub(super) command: &'static [&'static str],
    pub(super) integration: IntegrationKind,
    pub(super) transport: Transport,
    pub(super) skill_dir: SkillDir,
    pub(super) user_instructions: Option<UserInstructions>,
    pub(super) instructions: Option<&'static [&'static str]>,
    pub(super) resume: Option<&'static [&'static str]>,
    pub(super) resume_latest: Option<&'static [&'static str]>,
    pub(super) fork: Option<&'static [&'static str]>,
    pub(super) add_dir: Option<&'static [&'static str]>,
    pub(super) model_args: Option<&'static [&'static str]>,
    pub(super) effort_args: Option<&'static [&'static str]>,
    pub(super) efforts: &'static [&'static str],
    pub(super) effort_variable: Option<&'static str>,
    pub(super) gate: Option<&'static [&'static str]>,
    pub(super) gate_resume: Option<&'static [&'static str]>,
    pub(super) review_result: &'static ResultFormat,
    pub(super) prompt_cache_minutes: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum SkillDir {
    /// Claude's config directory, which `CLAUDE_CONFIG_DIR` moves.
    Claude,
    /// `skills`, under the home directory, which the tool reads once one of
    /// its config `homes` there exists.
    Home {
        skills: &'static str,
        homes: &'static [&'static str],
    },
}

/// Where Codex, opencode and pi read skills, which `~/.codex` or
/// `~/.agents` shows is in use.
const AGENTS_SKILLS: SkillDir = SkillDir::Home {
    skills: ".agents/skills",
    homes: &[".codex", ".agents"],
};

impl SkillDir {
    pub(super) fn path(
        self,
        environment: &BTreeMap<String, OsString>,
        home: &Path,
    ) -> Result<SkillDirectory> {
        Ok(match self {
            Self::Claude => {
                let config =
                    crate::env::claude_config_dir_from(|name| environment.get(name).cloned())?
                        .unwrap_or_else(|| home.join(".claude"));
                SkillDirectory {
                    path: config.join("skills"),
                    homes: vec![config],
                }
            }
            Self::Home { skills, homes } => SkillDirectory {
                path: home.join(skills),
                homes: homes.iter().map(|relative| home.join(relative)).collect(),
            },
        })
    }
}

/// Where a tool reads the user's own instructions in every session.
#[derive(Debug, Clone, Copy)]
pub(super) enum UserInstructions {
    /// `CLAUDE.md` in Claude's config directory.
    Claude,
    /// `AGENTS.md` in `CODEX_HOME`, else `~/.codex`.
    Codex,
    /// `file` under the home directory, which the tool reads once its
    /// config `home` there exists.
    Home {
        file: &'static str,
        home: &'static str,
    },
}

impl UserInstructions {
    pub(super) fn path(
        self,
        environment: &BTreeMap<String, OsString>,
        home: &Path,
    ) -> Result<InstructionsFile> {
        let variable = |name: &str| environment.get(name).cloned();
        let (config, file) = match self {
            Self::Claude => {
                let config = crate::env::claude_config_dir_from(variable)?
                    .unwrap_or_else(|| home.join(".claude"));
                let file = config.join("CLAUDE.md");
                (config, file)
            }
            Self::Codex => {
                let config =
                    crate::env::codex_home_from(variable)?.unwrap_or_else(|| home.join(".codex"));
                let file = config.join("AGENTS.md");
                (config, file)
            }
            Self::Home { file, home: config } => (home.join(config), home.join(file)),
        };
        Ok(InstructionsFile {
            path: file,
            homes: vec![config],
        })
    }
}

/// How long the prompt cache of a Codex session lives after its last
/// request, which a resume in a new process reads as well: the least the
/// OpenAI models Codex runs keep it, though some keep it for hours.
const CODEX_PROMPT_CACHE_MINUTES: u64 = 45;

pub const PROVIDERS: &[Provider] = &[
    Provider {
        name: "codex",
        integration: IntegrationKind::Codex,
        transport: Transport::Terminal,
        command: &["codex", "{args}"],
        skill_dir: AGENTS_SKILLS,
        user_instructions: Some(UserInstructions::Codex),
        instructions: Some(&["-c", "developer_instructions={instructions_toml}"]),
        resume: Some(&["resume", "{session}", "--cd", "."]),
        // Codex's worktrees feature widens `--last` to every linked worktree
        // of the repository; restore this workspace's session.
        resume_latest: Some(&[
            "resume",
            "--last",
            "--cd",
            ".",
            "-c",
            "features.worktrees=false",
        ]),
        // A forked session keeps its directory, or asks for one, unless
        // told where to work.
        fork: Some(&["fork", "{session}", "--cd", "{directory}"]),
        add_dir: Some(&["--add-dir", "{directory}"]),
        model_args: Some(&["-m", "{model}"]),
        effort_args: Some(&["-c", "model_reasoning_effort=\"{effort}\""]),
        efforts: &["minimal", "low", "medium", "high", "xhigh"],
        effort_variable: None,
        // Its permissions read every file and write none, and its network
        // reaches Unix sockets, the daemon's among them, which Linux cannot
        // allow one by one, but no host: the proxy it goes through allows
        // none. It returns the result its schema describes.
        gate: Some(&[
            "exec",
            "-c",
            "default_permissions=\"shoal_gate\"",
            "-c",
            "permissions.shoal_gate.filesystem={\":root\"=\"read\"}",
            "-c",
            "permissions.shoal_gate.network.enabled=true",
            "-c",
            "permissions.shoal_gate.network.dangerously_allow_all_unix_sockets=true",
            "-c",
            "features.network_proxy=true",
            "-c",
            "approval_policy=\"never\"",
            "--output-schema",
            "{schema}",
            "--output-last-message",
            "{output}",
            "{prompt}",
        ]),
        gate_resume: Some(&[
            "exec",
            "resume",
            "-c",
            "default_permissions=\"shoal_gate\"",
            "-c",
            "permissions.shoal_gate.filesystem={\":root\"=\"read\"}",
            "-c",
            "permissions.shoal_gate.network.enabled=true",
            "-c",
            "permissions.shoal_gate.network.dangerously_allow_all_unix_sockets=true",
            "-c",
            "features.network_proxy=true",
            "-c",
            "approval_policy=\"never\"",
            "--output-schema",
            "{schema}",
            "--output-last-message",
            "{output}",
            "{session}",
            "{prompt}",
        ]),
        review_result: &output::CODEX,
        prompt_cache_minutes: Some(CODEX_PROMPT_CACHE_MINUTES),
    },
    Provider {
        name: "claude",
        integration: IntegrationKind::Claude,
        transport: Transport::Terminal,
        command: &["claude"],
        skill_dir: SkillDir::Claude,
        user_instructions: Some(UserInstructions::Claude),
        instructions: Some(&["--append-system-prompt", "{instructions}"]),
        resume: Some(&["--resume", "{session}"]),
        resume_latest: Some(&["--continue"]),
        fork: Some(&["--resume", "{session}", "--fork-session"]),
        // `--add-dir` takes every following argument up to the next option,
        // which would include a prompt; the joined form takes one.
        add_dir: Some(&["--add-dir={directory}"]),
        model_args: Some(&["--model", "{model}"]),
        effort_args: Some(&["--effort", "{effort}"]),
        efforts: &["low", "medium", "high", "xhigh", "max"],
        effort_variable: Some("CLAUDE_CODE_EFFORT_LEVEL"),
        // Tool lists take every following argument, so they use the joined
        // form and the prompt comes first. Read-only whatever the user's or
        // the repository's settings allow: none of them load, anything not
        // approved here is denied, and the sandbox keeps commands from
        // writing outside the checkout, as `git diff --output` would. Its
        // sandbox reaches Unix sockets, the daemon's among them, and the
        // allowed tools reach them only through `shoal`.
        gate: Some(&[
            "-p",
            "{prompt}",
            "--output-format",
            "json",
            "--json-schema",
            "{schema_json}",
            "--setting-sources=",
            "--permission-mode=dontAsk",
            "--tools=Read,Grep,Glob,Bash",
            "--allowedTools=Read,Grep,Glob,Bash(git diff:*),Bash(git log:*),Bash(git show:*),Bash(git blame:*),Bash(shoal:*)",
            "--settings={\"sandbox\":{\"enabled\":true,\"failIfUnavailable\":true,\"autoAllowBashIfSandboxed\":false,\"allowUnsandboxedCommands\":false,\"network\":{\"allowAllUnixSockets\":true}}}",
        ]),
        gate_resume: Some(&[
            "-p",
            "{prompt}",
            "--output-format",
            "json",
            "--json-schema",
            "{schema_json}",
            "--setting-sources=",
            "--permission-mode=dontAsk",
            "--tools=Read,Grep,Glob,Bash",
            "--allowedTools=Read,Grep,Glob,Bash(git diff:*),Bash(git log:*),Bash(git show:*),Bash(git blame:*),Bash(shoal:*)",
            "--settings={\"sandbox\":{\"enabled\":true,\"failIfUnavailable\":true,\"autoAllowBashIfSandboxed\":false,\"allowUnsandboxedCommands\":false,\"network\":{\"allowAllUnixSockets\":true}}}",
            "--resume",
            "{session}",
        ]),
        review_result: &output::CLAUDE,
        prompt_cache_minutes: None,
    },
    // opencode and pi also read `~/.agents/skills`, so they share Codex's copy.
    Provider {
        name: "opencode",
        integration: IntegrationKind::None,
        transport: Transport::Acp,
        command: &["opencode", "acp"],
        skill_dir: AGENTS_SKILLS,
        user_instructions: Some(UserInstructions::Home {
            file: ".config/opencode/AGENTS.md",
            home: ".config/opencode",
        }),
        instructions: None,
        resume: None,
        resume_latest: None,
        fork: None,
        add_dir: None,
        model_args: None,
        effort_args: None,
        efforts: &[],
        effort_variable: None,
        gate: None,
        gate_resume: None,
        review_result: &output::PLAIN,
        prompt_cache_minutes: None,
    },
    Provider {
        name: "pi",
        integration: IntegrationKind::None,
        transport: Transport::Terminal,
        command: &["pi"],
        skill_dir: AGENTS_SKILLS,
        user_instructions: Some(UserInstructions::Home {
            file: ".pi/agent/AGENTS.md",
            home: ".pi",
        }),
        instructions: None,
        resume: None,
        resume_latest: None,
        fork: None,
        add_dir: None,
        model_args: None,
        effort_args: None,
        efforts: &[],
        effort_variable: None,
        gate: None,
        gate_resume: None,
        review_result: &output::PLAIN,
        prompt_cache_minutes: None,
    },
    Provider {
        name: "grok",
        integration: IntegrationKind::None,
        transport: Transport::Acp,
        command: &["grok", "agent", "stdio"],
        skill_dir: SkillDir::Home {
            skills: ".grok/skills",
            homes: &[".grok"],
        },
        user_instructions: None,
        instructions: None,
        resume: None,
        resume_latest: None,
        fork: None,
        add_dir: None,
        model_args: None,
        effort_args: None,
        efforts: &[],
        effort_variable: None,
        gate: None,
        gate_resume: None,
        review_result: &output::PLAIN,
        prompt_cache_minutes: None,
    },
];

pub(super) fn find(name: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.name == name)
}

pub fn default_commands() -> Commands {
    PROVIDERS
        .iter()
        .map(|provider| {
            let argv = provider.command.iter().map(|arg| arg.to_string()).collect();
            (provider.name.to_owned(), argv)
        })
        .collect()
}
