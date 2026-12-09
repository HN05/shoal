use shoal_core::proxy::Route;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::executions::AccountFingerprint;

use super::*;

fn keyed(tool: &str, key: &str) -> QueuedSender {
    QueuedSender {
        entry: QueueEntryId::from(tool),
        execution: None,
        tool: tool.into(),
        model: Some("opus".into()),
        route: Route::Keyed {
            upstream: "https://gateway".into(),
        },
        key: Some(Value::Written(key.into())),
    }
}

fn tools(unknown: &[Unknown]) -> Vec<&str> {
    unknown
        .iter()
        .map(|unknown| unknown.tool.as_ref())
        .collect()
}

#[test]
fn each_keyed_tool_without_a_known_account_is_listed_once() {
    let mut own_login = keyed("codex", "k");
    own_login.route = Route::OwnLogin;
    let senders = [keyed("claude", "k"), keyed("claude", "k"), own_login];
    assert_eq!(tools(&unknown(&Limits::default(), &senders)), ["claude"]);
}

#[test]
fn a_tool_whose_account_a_report_named_is_not_listed() {
    let mut limits = Limits::default();
    let account = UpstreamAccount {
        upstream: "https://gateway".into(),
        account: AccountFingerprint::of_digest("a1".into()),
    };
    limits.learn_sent_account(&"claude".into(), account);
    assert_eq!(
        tools(&unknown(&limits, &[keyed("claude", "k")])),
        Vec::<String>::new()
    );
}

#[test]
fn a_key_that_did_not_resolve_is_tried_again_only_once_config_names_another() {
    let mut limits = Limits::default();
    limits.key_unresolved(&"claude".into(), Value::Written("k".into()));
    assert_eq!(
        tools(&unknown(&limits, &[keyed("claude", "k")])),
        Vec::<String>::new()
    );
    assert_eq!(
        tools(&unknown(&limits, &[keyed("claude", "other")])),
        ["claude"]
    );
}
