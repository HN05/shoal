use shoal_protocol::list_status::ListStatus;
use shoal_protocol::protocol::ErrorCode;
use shoal_protocol::sections::{SectionSummary, UnreadSections};
use shoal_protocol::status_lines::{Line, SpaceLine, StatusLine};

use super::*;

fn space_line() -> StatusLine {
    StatusLine {
        selector: "s12".parse().unwrap(),
        line: Line::Space(SpaceLine {
            name: "Store change log rollout".into(),
            chat: true,
            mode: None,
            agent: None,
            status: ListStatus::Working,
            machine: Some("m1".parse().unwrap()),
            prs: Vec::new(),
            blockers: Vec::new(),
        }),
    }
}

#[test]
fn an_overview_lists_relations_then_sections_by_the_selector_that_shows_more() {
    let overview = Overview {
        line: space_line(),
        fields: None,
        relations: vec![
            RelationSummary {
                step: Kind::Space,
                total: 2,
                noted: 1,
            },
            RelationSummary {
                step: Kind::Pr,
                total: 1,
                noted: 0,
            },
        ],
        sections: vec![
            SectionSummary {
                section: Section::Progress,
                summary: Summary::Text {
                    text: "#4450 merged".into(),
                },
            },
            SectionSummary {
                section: Section::Edits,
                summary: Summary::Count {
                    count: 14,
                    noted: 3,
                },
            },
        ],
        unread: Vec::new(),
        partial: Vec::new(),
    };
    assert_eq!(
        overview_lines(&overview, Palette::stdout(true), UnixTime::from_seconds(0)),
        [
            "s12  Store change log rollout  chat · working · m1",
            "  /s         2 spaces, 1 blocked or waiting",
            "  /pr        1 PR",
            "  /progress  #4450 merged",
            "  /edits     14 edits, 3 mixed",
        ]
    );
}

#[test]
fn a_section_that_could_not_be_read_says_why() {
    let summary = Summary::Unread {
        code: ErrorCode::OperationFailed,
        error: "the worktree is missing".into(),
    };
    assert_eq!(
        summary_text(Section::Conflicts, &summary, Palette::stdout(true)),
        "not read: the worktree is missing"
    );
}

#[test]
fn a_failure_that_kept_several_sections_unread_shows_once_after_the_rest() {
    let overview = Overview {
        line: space_line(),
        fields: None,
        relations: vec![RelationSummary {
            step: Kind::Alert,
            total: 26,
            noted: 26,
        }],
        sections: vec![SectionSummary {
            section: Section::Log,
            summary: Summary::Unread {
                code: ErrorCode::OperationFailed,
                error: "the log is locked".into(),
            },
        }],
        unread: vec![UnreadSections {
            sections: vec![Section::Progress, Section::Blockers, Section::Diff],
            code: ErrorCode::MachineUnreachable,
            error: "s12 runs on m1, which is offline".into(),
        }],
        partial: Vec::new(),
    };
    assert_eq!(
        overview_lines(&overview, Palette::stdout(true), UnixTime::from_seconds(0)),
        [
            "s12  Store change log rollout  chat · working · m1",
            "  /a    26 alerts, 26 unread",
            "  /log  not read: the log is locked",
            "  3 sections not read: s12 runs on m1, which is offline",
        ]
    );
    assert_eq!(
        listed_paths(&overview),
        ["/a", "/log", "/progress", "/blockers", "/diff"],
        "a section that was not read may hold something"
    );
}

#[test]
fn a_kind_named_in_several_words_counts_in_the_plural() {
    let runs = RelationSummary {
        step: Kind::Ci,
        total: 3,
        noted: 0,
    };
    assert_eq!(relation_text(&runs), "3 CI runs");
    let repositories = RelationSummary {
        step: Kind::Repository,
        total: 2,
        noted: 0,
    };
    assert_eq!(relation_text(&repositories), "2 repositories");
}
