use super::*;

/// Worktree `number` with the spaces of `accessors`, each a number, a name
/// and its access, hold and whether it works there.
fn listed(number: u32, accessors: serde_json::Value) -> ListedWorktree {
    serde_json::from_value(serde_json::json!({
        "worktree": {"id": format!("w{number}"), "number": number,
            "path": format!("/work/{number}"), "branch": format!("b{number}")},
        "accessors": accessors,
    }))
    .unwrap()
}

#[test]
fn the_picker_lists_each_space_with_the_worktrees_it_reaches() {
    let listed = [
        listed(
            7,
            serde_json::json!([
                {"id": "fix", "number": 12, "name": "fix", "access": "write", "hold": {},
                    "works_there": true},
                {"id": "user", "number": 0, "name": "user", "access": "read"},
            ]),
        ),
        // A worktree whose worker is gone, which only its holder reaches.
        listed(
            3,
            serde_json::json!([
                {"id": "user", "number": 0, "name": "user", "access": "write",
                    "hold": {"reason": "keeps it"}},
            ]),
        ),
    ];

    let rows = by_space(&listed);
    let entries = picker_entries(&rows, Palette::stdout(true));
    let labels: Vec<&str> = entries.iter().map(|(_, label)| label.as_str()).collect();

    assert_eq!(
        labels,
        [
            "s0 user  w3  writes               holds: keeps it  b3 at /work/3",
            "s0 user  w7  reads                                 b7 at /work/7",
            "s12 fix  w7  writes, works there  holds            b7 at /work/7",
        ]
    );
    let picked: Vec<(&str, &str)> = (rows.iter())
        .map(|(accessor, worktree)| (accessor.id.as_str(), worktree.id.as_str()))
        .collect();
    assert_eq!(picked, [("user", "w3"), ("user", "w7"), ("fix", "w7")]);
}
