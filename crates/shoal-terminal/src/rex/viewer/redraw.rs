//! When a program has redrawn after a view resized its block. Rex reports each resize in the
//! block's stream ahead of the output the program writes after it, so output counts as the
//! redraw only once the stream reported the view's size.
use shoal_rex::data::{Metadata, StreamEvent};

use super::terminal::Size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Redraw {
    size: Size,
    resized: bool,
}

impl Redraw {
    /// Awaits the program's redraw at `size`, which the view just gave the block.
    pub(super) fn at(size: Size) -> Self {
        Self {
            size,
            resized: false,
        }
    }

    /// Whether the program has redrawn once the view received `event`.
    pub(super) fn redrawn_by(&mut self, event: &StreamEvent) -> bool {
        match event {
            StreamEvent::Metadata(Metadata::Resize(resize)) => {
                self.resized = (resize.columns, resize.rows) == (self.size.columns, self.size.rows);
                false
            }
            StreamEvent::Output(_) => self.resized,
            StreamEvent::Snapshot { .. } | StreamEvent::Metadata(_) | StreamEvent::Ended(_) => {
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
