use shoal_rex::data::{Metadata, Resize, StreamEvent};

use super::{super::terminal::Size, Redraw};

const VIEW: Size = Size {
    columns: 100,
    rows: 30,
};

fn resized(columns: u16, rows: u16) -> StreamEvent {
    StreamEvent::Metadata(Metadata::Resize(Resize {
        columns,
        rows,
        cell_width_px: 8,
        cell_height_px: 16,
        owner: None,
    }))
}

fn output(text: &str) -> StreamEvent {
    StreamEvent::Output(text.as_bytes().to_vec())
}

/// Each event in turn, with whether the redraw had happened once it arrived.
fn redrawn(events: &[StreamEvent]) -> Vec<bool> {
    let mut redraw = Redraw::at(VIEW);
    events
        .iter()
        .map(|event| redraw.redrawn_by(event))
        .collect()
}

#[test]
fn output_written_before_the_resize_is_not_the_redraw() {
    let events = [output("l"), resized(100, 30), output("\x1b[H")];
    assert_eq!(redrawn(&events), [false, false, true]);
}

#[test]
fn output_after_another_views_size_is_not_the_redraw() {
    let events = [
        resized(100, 30),
        resized(90, 20),
        output("redraw at 90x20"),
        resized(100, 30),
        output("redraw at 100x30"),
    ];
    assert_eq!(redrawn(&events), [false, false, false, false, true]);
}
