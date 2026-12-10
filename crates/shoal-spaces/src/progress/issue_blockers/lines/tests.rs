use super::IssueLine;

fn item(path: &str) -> shoal_forge_types::items::reference::ItemRef {
    format!("https://forge.example/team/app/{path}")
        .parse()
        .unwrap()
}

pub(super) fn lines() -> Vec<IssueLine> {
    vec![
        IssueLine {
            issue: item("issues/42"),
            blocker: item("pulls/13"),
            listed: true,
        },
        IssueLine {
            issue: item("issues/42"),
            blocker: item("issues/12"),
            listed: false,
        },
    ]
}
