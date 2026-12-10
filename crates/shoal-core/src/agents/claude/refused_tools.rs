//! The Claude Code tools Shoal refuses: they wait in, or keep state in, the
//! agent's own process, where Shoal's stops end them and only someone attached
//! to its terminal sees them. Each refusal names Shoal's replacement.
use serde_json::{Value, json};

/// Tools that `matcher` names, refused with `reason`.
struct Refusal {
    matcher: &'static str,
    reason: &'static str,
}

const REFUSALS: [Refusal; 2] = [
    Refusal {
        matcher: "ScheduleWakeup|CronCreate|CronDelete",
        reason: "Shoal stops idle agents, which ends the timers this tool \
            keeps. Run `shoal sleep --for <duration> -- <prompt>` (or `--until HH:MM`) \
            instead: Shoal sends the prompt when it is due, waking the agent if it \
            sleeps. A loop sets its next timer at the end of each turn.",
    },
    Refusal {
        matcher: "AskUserQuestion",
        reason: "This dialog waits in your terminal, where neither your \
            coordinator nor the user's inbox sees it, and blocks Shoal's \
            alerts until answered. Ask your coordinator in a Shoal thread \
            instead: `shoal thread open \"<name>\"`, then \
            `shoal send <thread> \"<question>\"`, adding `--choice <option>` \
            for each option, `--recommend <option>` and `--reason <why>` for \
            a choice. When your work is ready for the user, run `shoal ready`. \
            Then end your turn: the answer arrives as an alert.",
    },
];

/// The groups that refuse each tool before it runs, from its name alone,
/// which the matcher reads, without running Shoal.
pub(super) fn hooks() -> impl Iterator<Item = (&'static str, Value)> {
    REFUSALS.iter().map(Refusal::group)
}

impl Refusal {
    fn group(&self) -> (&'static str, Value) {
        let decision = json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": self.reason,
        }});
        let group = json!({
            "matcher": self.matcher,
            "hooks": [{
                "type": "command",
                "command": format!("printf '%s\\n' {}", crate::shell::quote(&[decision.to_string()])),
                "timeout": 10,
            }],
        });
        ("PreToolUse", group)
    }
}
