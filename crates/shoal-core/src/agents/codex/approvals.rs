use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub(super) fn state(events: &Map<String, Value>) -> toml::Value {
    let mut state = toml::Table::new();
    for (event, groups) in events {
        let (Some(label), Some(groups)) = (event_label(event), groups.as_array()) else {
            continue;
        };
        for (index, group) in groups.iter().enumerate() {
            if let Ok(group) = Group::deserialize(group) {
                group.approve(label, index, &mut state);
            }
        }
    }
    toml::Value::Table(state)
}

fn event_label(event: &str) -> Option<&'static str> {
    Some(match event {
        "PreToolUse" => "pre_tool_use",
        "PostToolUse" => "post_tool_use",
        "SessionStart" => "session_start",
        "UserPromptSubmit" => "user_prompt_submit",
        "SubagentStart" => "subagent_start",
        "SubagentStop" => "subagent_stop",
        "Stop" => "stop",
        _ => return None,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group<'a> {
    matcher: Option<&'a str>,
    #[serde(borrow)]
    hooks: Vec<Handler<'a>>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Handler<'a> {
    Command {
        command: &'a str,
        timeout: std::num::NonZeroU64,
    },
}

impl Group<'_> {
    fn approve(self, event: &str, group: usize, state: &mut toml::Table) {
        for (index, handler) in self.hooks.into_iter().enumerate() {
            let key = format!("/<session-flags>/config.toml:{event}:{group}:{index}");
            let hash = handler.hash(event, self.matcher);
            state.insert(
                key,
                toml::Value::Table(toml::Table::from_iter([(
                    "trusted_hash".to_owned(),
                    hash.into(),
                )])),
            );
        }
    }
}

impl Handler<'_> {
    // Codex 0.177.3 discovery hashes one normalized handler at a time.
    fn hash(self, event: &str, matcher: Option<&str>) -> String {
        let Self::Command { command, timeout } = self;
        let mut identity = json!({
            "event_name": event,
            "hooks": [{"type": "command", "command": command, "timeout": timeout, "async": false}],
        });
        if let Some(matcher) = matcher {
            identity["matcher"] = matcher.into();
        }
        identity.sort_all_objects();
        let digest = Sha256::digest(identity.to_string());
        format!("sha256:{}", hex::encode(digest))
    }
}
