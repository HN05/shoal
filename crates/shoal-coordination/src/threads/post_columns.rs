//! A post's surface is an A2UI `createSurface` message, whose shape that
//! standard decides.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use shoal_protocol::{surfaces::Surface, threads::Answer};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoredAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<i64>,
    action: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    values: Map<String, Value>,
}

impl StoredAnswer {
    /// With the post it answers renumbered by `renumbered`, which gives
    /// none for a post that did not come along.
    pub(super) fn answering(self, renumbered: impl Fn(i64) -> Option<i64>) -> Self {
        Self {
            post: self.post.and_then(renumbered),
            ..self
        }
    }
}

pub(super) fn stored_surface(surface: &Surface) -> Value {
    surface.as_json().clone()
}

pub(super) fn read_surface(stored: Value) -> Surface {
    Surface::new(stored)
}

pub(super) fn stored_answer(answer: &Answer) -> StoredAnswer {
    let Answer {
        post,
        action,
        values,
    } = answer.clone();
    StoredAnswer {
        post,
        action,
        values,
    }
}

pub(super) fn read_answer(stored: StoredAnswer) -> Answer {
    let StoredAnswer {
        post,
        action,
        values,
    } = stored;
    Answer {
        post,
        action,
        values,
    }
}
