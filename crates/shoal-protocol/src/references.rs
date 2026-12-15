//! What a post or an alert points at: the entities its text names with
//! `[[selector]]`, and, for a post, places in code.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Kind, Query, Reader, Selector};

use crate::code::CodeRef;

/// The most `[[selector]]` references one text makes.
pub const MAX_REFERENCES: usize = 20;

/// The most members of a set a reference keeps; the rest it counts.
pub const MAX_MEMBERS: usize = 20;

/// The most members a set's plain text lists before it counts the rest.
const LISTED_MEMBERS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum Reference {
    Entities(Mention),
    Code(CodeRef),
}

impl Reference {
    pub fn code(&self) -> Option<&CodeRef> {
        match self {
            Self::Code(code) => Some(code),
            Self::Entities(_) => None,
        }
    }

    pub fn code_mut(&mut self) -> Option<&mut CodeRef> {
        match self {
            Self::Code(code) => Some(code),
            Self::Entities(_) => None,
        }
    }

    pub fn mention(&self) -> Option<&Mention> {
        match self {
            Self::Entities(mention) => Some(mention),
            Self::Code(_) => None,
        }
    }
}

/// The entities one `[[selector]]` in a text names, as they stood when the
/// text was written. A set keeps its members of that moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mention {
    /// The selector between the brackets as its writer wrote it, which
    /// the text holds.
    pub written: String,
    /// What it names: in full as Shoal keeps it, and in the reader's own
    /// numbering as a reader receives it. A current entity, such as `.`,
    /// is the entity it was.
    pub selector: Query,
    /// The entities it named, at most [`MAX_MEMBERS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<Mentioned>,
    /// How many entities it named in all.
    pub total: usize,
}

/// One entity a reference names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mentioned {
    pub selector: Selector,
    /// The selector each space that numbered the thread when the text was
    /// written gives it, for a thread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<Selector>,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its state when the text was written, in words, such as `working`
    /// or `open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Mention {
    /// It in the numbering of `reader`, from its whole selectors.
    pub fn read_by(mut self, reader: &Reader) -> Self {
        for entity in &mut self.entities {
            entity.selector = entity.read_by(reader);
        }
        self.selector = match (&self.selector, &self.entities[..]) {
            (Query::One(_), [entity]) => Query::One(entity.selector),
            (selector, _) => selector.read_by(reader),
        };
        self
    }

    /// Its plain text: the selector with what it named.
    pub fn text(&self) -> String {
        match (&self.selector, &self.entities[..]) {
            (Query::One(_), [entity]) => entity.text(),
            (selector, []) => format!("{selector} (none)"),
            (selector, entities) => {
                let listed = entities.iter().take(LISTED_MEMBERS).map(Mentioned::text);
                let mut members: Vec<String> = listed.collect();
                let more = self.total.saturating_sub(members.len());
                if more > 0 {
                    members.push(format!("and {more} more"));
                }
                format!("{selector} ({})", members.join("; "))
            }
        }
    }
}

impl Mentioned {
    /// Its selector as `reader` numbers it: the reader's own number of a
    /// thread its space numbers, else its whole selector without the
    /// reader's owner.
    fn read_by(&self, reader: &Reader) -> Selector {
        let own = (self.numbers.iter()).find(|number| reader.read(**number) != **number);
        reader.read(*own.unwrap_or(&self.selector))
    }

    /// Its selector, with its name and state where it has them.
    pub fn text(&self) -> String {
        let about: Vec<&str> = [&self.name, &self.state]
            .into_iter()
            .flatten()
            .map(|text| text.as_str())
            .collect();
        match about[..] {
            [] => self.selector.to_string(),
            _ => format!("{} ({})", self.selector, about.join(", ")),
        }
    }
}

/// `references` in the numbering of `reader`.
pub fn read_by(references: Vec<Reference>, reader: &Reader) -> Vec<Reference> {
    (references.into_iter())
        .map(|reference| match reference {
            Reference::Entities(mention) => Reference::Entities(mention.read_by(reader)),
            code => code,
        })
        .collect()
}

/// `text` with each `[[selector]]` a mention of `references` stands for
/// replaced by the mention's plain text. A selector none stands for stays
/// as written.
pub fn rendered(text: &str, references: &[Reference]) -> String {
    let mentions: Vec<&Mention> = references.iter().filter_map(Reference::mention).collect();
    rendered_with(text, &mentions, Mention::text)
}

/// [`rendered`], for the mentions alone.
pub fn rendered_mentions(text: &str, mentions: &[Mention]) -> String {
    let mentions: Vec<&Mention> = mentions.iter().collect();
    rendered_with(text, &mentions, Mention::text)
}

/// `text` with each `[[selector]]` that a mention of `mentions` stands for
/// written by the mention's whole selector, and those mentions written so:
/// a text that quotes several writers then names each entity once.
pub fn written_whole(text: &str, mentions: &[Mention]) -> (String, Vec<Mention>) {
    let mentions: Vec<&Mention> = mentions.iter().collect();
    let text = rendered_with(text, &mentions, |mention| format!("[[{}]]", mention.selector));
    let whole = (mentions.into_iter())
        .map(|mention| Mention {
            written: mention.selector.to_string(),
            ..mention.clone()
        })
        .collect();
    (text, whole)
}

fn rendered_with(text: &str, mentions: &[&Mention], render: impl Fn(&Mention) -> String) -> String {
    if mentions.is_empty() {
        return text.to_owned();
    }
    let mut rendered = String::with_capacity(text.len());
    let mut copied = 0;
    for (span, selector) in shoal_selectors::reference_spans(text) {
        let Some(mention) = mentions.iter().find(|mention| mention.written == selector) else {
            continue;
        };
        rendered.push_str(&text[copied..span.start]);
        rendered.push_str(&render(mention));
        copied = span.end;
    }
    rendered.push_str(&text[copied..]);
    rendered
}

#[cfg(test)]
mod tests;
