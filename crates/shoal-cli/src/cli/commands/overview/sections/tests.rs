use shoal_protocol::config::permissions::{PermissionKey, Permissions, PermissionsConfig};
use shoal_protocol::model::CleanupReason;
use shoal_protocol::time::UnixTime;

use super::*;

#[test]
fn cleanup_names_when_its_grace_period_ends() {
    let cleanup = Cleanup {
        reason: CleanupReason::Held,
        at: Some(UnixTime::from_seconds(1_795_900_000)),
        completion: None,
        error: None,
    };
    let lines = cleanup_lines(&cleanup, Palette::stdout(true));
    assert!(lines[1].starts_with("grace period ends at "), "{lines:?}");
}

#[test]
fn each_permission_names_its_value_and_where_it_comes_from() {
    let permissions = Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS);
    let (value, from) = permissions.get(PermissionKey::Push);
    let lines = permission_lines(&permissions);
    let push = lines.iter().find(|line| line.starts_with("push "));
    let words = push.map(|line| line.split_whitespace().collect::<Vec<_>>());
    let from = from.to_string();
    assert_eq!(words, Some(vec!["push", value, from.as_str()]), "{lines:?}");
}

#[test]
fn progress_numbers_its_steps_and_marks_the_current_one() {
    let progress: shoal_protocol::progress::Progress = serde_json::from_value(serde_json::json!({
        "status": "Reproduced",
        "steps": [
            {"name": "Reproduce", "done": true, "blockers": []},
            {"name": "Fix", "done": false, "blockers": []},
        ],
        "current": 2,
        "updated_at": 0,
    }))
    .unwrap();
    let lines = progress_lines(Some(&progress), Palette::stdout(true));
    assert_eq!(
        lines,
        ["Reproduced", "1. [x] Reproduce", "2. [ ] Fix  (current)"]
    );
}
