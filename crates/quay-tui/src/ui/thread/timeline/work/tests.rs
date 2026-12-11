use quay_core::views::thread::{Detail, DetailTone, StepState, Work, WorkState};
use ratatui::style::Color;

use super::lines;
use crate::ui::Tick;

fn work(state: WorkState, subject: &str, details: &[(&str, DetailTone)]) -> Work {
    Work {
        state,
        verb: "Ran".to_owned(),
        subject: subject.to_owned(),
        details: (details.iter())
            .map(|(text, tone)| Detail {
                text: (*text).to_owned(),
                tone: *tone,
            })
            .collect(),
    }
}

fn shown(work: &Work, columns: usize) -> Vec<String> {
    (lines(work, Tick(0), columns).iter())
        .map(ToString::to_string)
        .collect()
}

#[test]
fn details_hang_under_the_item_from_one_branch() {
    let details = [("one", DetailTone::Muted), ("two", DetailTone::Muted)];
    let ran = work(WorkState::Done, "ls", &details);
    assert_eq!(shown(&ran, 40), ["• Ran ls", "  └ one", "    two"]);
}

#[test]
fn a_long_subject_takes_two_lines_and_one_of_several_lines_shows_on_one() {
    let long = work(WorkState::Done, "aaaa bbbb cccc dddd eeee ffff", &[]);
    assert_eq!(shown(&long, 12), ["• Ran aaaa", "  bbbb cccc …"]);
    let script = work(WorkState::Done, "set -e\ncargo test", &[]);
    assert_eq!(shown(&script, 40), ["• Ran set -e ⏎ cargo test"]);
}

#[test]
fn a_detail_shows_its_tones_mark_and_is_cut_to_the_width() {
    let details = [
        ("removed", DetailTone::Removed),
        ("added", DetailTone::Added),
        ("finished", DetailTone::Step(StepState::Done)),
        ("under way", DetailTone::Step(StepState::Current)),
        ("\tindented and far too long", DetailTone::Plain),
    ];
    let shown = shown(&work(WorkState::Done, "", &details), 20);
    assert_eq!(
        shown,
        [
            "• Ran",
            "  └ - removed",
            "    + added",
            "    ✔ finished",
            "    □ under way",
            "        indented an…"
        ]
    );
}

#[test]
fn the_bullet_tells_how_the_work_went() {
    let bullet = |state| {
        let lines = lines(&work(state, "ls", &[]), Tick(3), 40);
        let span = &lines[0].spans[0];
        (span.content.to_string(), span.style.fg)
    };
    assert_eq!(
        bullet(WorkState::Done),
        ("• ".to_owned(), Some(Color::Green))
    );
    assert_eq!(bullet(WorkState::Failed).1, Some(Color::Red));
    assert_eq!(
        bullet(WorkState::Running).0,
        format!("{} ", Tick(3).spinner())
    );
}
