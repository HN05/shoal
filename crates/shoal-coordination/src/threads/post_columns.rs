//! How a post's row holds the surface it offers and the answer it gives,
//! each as JSON.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use shoal_protocol::{surfaces::Surface, threads::Answer};
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// The surface a post offers: an A2UI `createSurface` message, whose
    /// shape that standard decides.
    pub SurfaceRecord(Value) in thread_posts.ui;
    schema = crate::SCHEMA;
    samples = tests::surfaces();
}

shoal_store::stored_record! {
    /// The answer a post gives to a surface.
    pub AnswerRecord(StoredAnswer) in thread_posts.answer;
    schema = crate::SCHEMA;
    samples = tests::answers();
}

/// What a post's row keeps of its [`Answer`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoredAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<i64>,
    action: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    values: Map<String, Value>,
}

pub(super) fn surface_column(surface: &Surface) -> Json<SurfaceRecord> {
    Json::new(surface.as_json().clone())
}

pub(super) fn read_surface(stored: Json<SurfaceRecord>) -> Surface {
    Surface::new(stored.into_inner())
}

pub(super) fn answer_column(answer: &Answer) -> Json<AnswerRecord> {
    let Answer {
        post,
        action,
        values,
    } = answer.clone();
    Json::new(StoredAnswer {
        post,
        action,
        values,
    })
}

pub(super) fn read_answer(stored: Json<AnswerRecord>) -> Answer {
    let StoredAnswer {
        post,
        action,
        values,
    } = stored.into_inner();
    Answer {
        post,
        action,
        values,
    }
}

#[cfg(test)]
mod tests;
