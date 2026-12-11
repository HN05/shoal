use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::Path,
};

use crate::agent::ModelChoice;
use shoal_ids::agent_session_ids::AgentSessionId;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    pub(super) set: BTreeMap<String, String>,
    pub remove: BTreeSet<String>,
}

impl Environment {
    /// An agent's environment that sets `variable` to `value`, for the
    /// tests of what a launch gives the agent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn setting(variable: &str, value: &str) -> Self {
        Self {
            set: BTreeMap::from([(variable.to_owned(), value.to_owned())]),
            remove: BTreeSet::new(),
        }
    }

    pub(crate) fn values(&self, home: &Path) -> BTreeMap<String, OsString> {
        self.set
            .iter()
            .map(|(variable, value)| {
                let value = match value.strip_prefix("~/") {
                    Some(relative) => home.join(relative).into_os_string(),
                    None => value.into(),
                };
                (variable.clone(), value)
            })
            .collect()
    }

    pub fn layer(&self, configured: &mut BTreeMap<String, OsString>, home: &Path) {
        for variable in &self.remove {
            configured.remove(variable);
        }
        configured.extend(self.values(home));
    }

    pub(crate) fn with_effort(&self, variable: Option<&str>, effort: Option<&str>) -> Self {
        let mut environment = self.clone();
        if let (Some(variable), Some(effort)) = (variable, effort) {
            environment.remove.remove(variable);
            environment
                .set
                .insert(variable.to_owned(), effort.to_owned());
        }
        environment
    }

    pub fn apply(&self, command: &mut std::process::Command, home: &Path) {
        for variable in &self.remove {
            command.env_remove(variable);
        }
        command.envs(self.values(home));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    pub instructions: Option<Vec<String>>,
    pub(crate) resume: Option<Vec<String>>,
    pub(crate) resume_latest: Option<Vec<String>>,
    pub(crate) fork: Option<Vec<String>>,
    pub(crate) add_dir: Option<Vec<String>>,
    pub(crate) model_args: Option<Vec<String>>,
    pub(crate) effort_args: Option<Vec<String>>,
    pub(crate) gate: Option<Vec<String>>,
    pub gate_resume: Option<Vec<String>>,
}

pub struct ReviewFields<'a> {
    pub prompt: &'a str,
    pub schema: Option<Schema<'a>>,
    pub output: &'a Path,
}

#[derive(Clone, Copy)]
pub struct Schema<'a> {
    pub file: &'a Path,
    pub json: &'a str,
}

impl Arguments {
    pub fn model_args(&self, choice: &ModelChoice) -> Result<Vec<OsString>, &'static str> {
        let mut args = Vec::new();
        for (value, template, name, field) in [
            (&choice.model, &self.model_args, "model_args", "{model}"),
            (&choice.effort, &self.effort_args, "effort_args", "{effort}"),
        ] {
            if let Some(value) = value {
                let template = template.as_ref().ok_or(name)?;
                args.extend(substitute(template, &[(field, value)]));
            }
        }
        Ok(args)
    }

    pub fn instruction_args(&self, instructions: &str) -> Option<Vec<OsString>> {
        let template = self.instructions.as_ref()?;
        if instructions.is_empty() {
            return Some(Vec::new());
        }
        let toml = toml::Value::String(instructions.to_owned()).to_string();
        Some(substitute(
            template,
            &[
                ("{instructions}", instructions),
                ("{instructions_toml}", &toml),
            ],
        ))
    }

    pub fn resume_args(&self, session: Option<&AgentSessionId>) -> Option<Vec<OsString>> {
        match session {
            Some(session) => self
                .resume
                .as_ref()
                .map(|template| substitute(template, &[("{session}", session.as_str())])),
            None => self
                .resume_latest
                .as_ref()
                .map(|template| substitute(template, &[])),
        }
    }

    pub fn fork_args(&self, session: &AgentSessionId, directory: &str) -> Option<Vec<OsString>> {
        self.fork.as_ref().map(|template| {
            substitute(
                template,
                &[("{session}", session.as_str()), ("{directory}", directory)],
            )
        })
    }

    pub fn gate_args(&self, fields: &ReviewFields) -> Option<Vec<OsString>> {
        Some(oneshot_args(self.gate.as_ref()?, fields, None))
    }

    pub fn gate_resume_args(
        &self,
        fields: &ReviewFields,
        session: &AgentSessionId,
    ) -> Option<Vec<OsString>> {
        Some(oneshot_args(
            self.gate_resume.as_ref()?,
            fields,
            Some(session),
        ))
    }

    pub fn gate_writes_output(&self) -> bool {
        names_output(self.gate.as_deref())
    }

    pub fn gate_resume_writes_output(&self) -> bool {
        names_output(self.gate_resume.as_deref())
    }

    pub fn add_dir_args(&self, directory: &Path) -> Vec<OsString> {
        let Some(template) = &self.add_dir else {
            return Vec::new();
        };
        // Placeholders render into text, which a path need not be.
        let Some(directory) = directory.to_str() else {
            return Vec::new();
        };
        substitute(template, &[("{directory}", directory)])
    }
}

fn names_output(template: Option<&[String]>) -> bool {
    template
        .into_iter()
        .flatten()
        .any(|arg| arg.contains("{output}"))
}

fn oneshot_args(
    template: &[String],
    fields: &ReviewFields,
    session: Option<&AgentSessionId>,
) -> Vec<OsString> {
    let output = fields.output.to_string_lossy();
    let mut named = vec![
        ("{prompt}", fields.prompt),
        ("{output}", &output),
        ("{session}", session.map_or("", AgentSessionId::as_str)),
    ];
    let schema = fields.schema.map(|schema| schema.file.to_string_lossy());
    if let (Some(file), Some(schema)) = (&schema, fields.schema) {
        named.extend([("{schema}", &**file), ("{schema_json}", schema.json)]);
    }
    substitute(template, &named)
}

fn substitute(template: &[String], fields: &[(&str, &str)]) -> Vec<OsString> {
    template
        .iter()
        .map(|arg| crate::placeholders::render(arg, fields).into())
        .collect()
}

pub fn oneshot_command(launcher: &[String], args: Vec<OsString>) -> Vec<OsString> {
    launcher
        .iter()
        .take_while(|word| word.as_str() != "{args}")
        .map(OsString::from)
        .chain(args)
        .collect()
}
