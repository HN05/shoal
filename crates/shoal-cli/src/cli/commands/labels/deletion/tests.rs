use crate::forge::{
    conventions::labels::{
        Identified, Label, LabelSource, deletion::DeletionPlan, uses::LabelUses,
    },
    numbers::LabelId,
};

use shoal_protocol::protocol::{ErrorCode, RemoteError};

use super::*;

fn planned(open_issues: u64, open_prs: u64) -> PlannedDeletion {
    PlannedDeletion {
        repository: "https://forge.example/team/repo".into(),
        plan: DeletionPlan {
            label: Identified {
                id: LabelId::new(7),
                label: Label {
                    name: "type/bug".into(),
                    description: "Broken".into(),
                    color: "#d73a4a".into(),
                    exclusive: false,
                    source: LabelSource::Repository,
                },
            },
            uses: LabelUses {
                open_issues,
                open_prs,
            },
        },
    }
}

#[test]
fn the_preview_counts_open_issues_and_prs_apart_and_warns_about_closed_ones() {
    let preview = preview(&planned(3, 1));
    let lines: Vec<_> = preview.lines().collect();
    assert_eq!(
        lines,
        [
            "Delete label type/bug from https://forge.example/team/repo",
            "  Label        type/bug (#d73a4a): Broken",
            "  Open issues  3",
            "  Open PRs     1, drafts included",
            "Closed issues and PRs lose the label too.",
        ]
    );
}

#[test]
fn an_unused_label_still_warns_that_closed_items_lose_it() {
    let deleted = outcome_text(&LabelDeletion::Deleted(planned(0, 0)));
    assert!(
        deleted.contains("0 open issues and 0 open PRs"),
        "{deleted}"
    );
    assert!(
        deleted.ends_with("\nClosed issues and PRs lost it too."),
        "{deleted}"
    );
}

#[test]
fn an_unconfirmed_deletion_is_canceled_and_names_the_label() {
    let canceled = settle(false, &planned(3, 1)).unwrap_err().to_string();
    assert!(
        canceled.contains("label type/bug is unchanged"),
        "{canceled}"
    );
    assert!(settle(true, &planned(3, 1)).is_ok());
}

#[test]
fn the_command_that_plans_again_quotes_the_name_and_keeps_the_repository() {
    assert_eq!(
        replan_command("good first issue", Some("team/tool")),
        "shoal label delete 'good first issue' --repo team/tool"
    );
    assert_eq!(
        replan_command("type/bug", None),
        "shoal label delete type/bug"
    );
}

#[test]
fn a_failed_deletion_names_the_command_and_keeps_the_daemons_code() {
    let refused = anyhow::Error::new(RemoteError {
        code: ErrorCode::ScopeDenied,
        message: "agents change labels only in their own repository".into(),
    });
    let failed = plan_again(refused, "shoal label delete type/bug");
    let json = crate::cli::output::json_error(&failed);
    assert_eq!(json.error.code, "scope_denied");
    assert!(
        json.error
            .message
            .contains("run shoal label delete type/bug again"),
        "{}",
        json.error.message
    );
}
