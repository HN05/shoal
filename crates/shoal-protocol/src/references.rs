//! What a post or an alert points at: the entities its text names with
//! `[[selector]]`, and, for a post, places in code.
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Bracketed, Kind, Query, Reader, Selector};

use crate::code::CodeRef;

/// Where a request's text was written, which decides what its
/// `[[selector]]` references name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WrittenIn {
    /// On the machine that reads the request: by a scoped caller in its own
    /// space, or by the user in their working directory, which resolves
    /// references as the user's selectors do.
    Here(Option<std::path::PathBuf>),
    /// As plain text, whose references its writer wrote out already: on
    /// another machine, which cannot resolve them here, or before joining
    /// its lines.
    PlainText,
}

impl Default for WrittenIn {
    fn default() -> Self {
        Self::HERE
    }
}

impl WrittenIn {
    /// By the caller in its own space, or by the user without a working
    /// directory.
    pub const HERE: Self = Self::Here(None);

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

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
    /// The key between the brackets that the text holds: the selector as
    /// its writer wrote it, or, in an alert that quotes posts, the whole
    /// selector, followed by `~2`, `~3` and so on for each other snapshot
    /// by that selector.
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
    rendered_plain(text, &mentions)
}

/// [`rendered`], for the mentions alone.
pub fn rendered_mentions(text: &str, mentions: &[Mention]) -> String {
    let mentions: Vec<&Mention> = mentions.iter().collect();
    rendered_plain(text, &mentions)
}

/// `text` with each reference a mention of `mentions` stands for written
/// out, and each escaped `\[[selector]]` without its backslash.
fn rendered_plain(text: &str, mentions: &[&Mention]) -> String {
    rendered_with(text, |bracketed| match bracketed.escaped {
        true => Some(text[bracketed.span.start + 1..bracketed.span.end].to_owned()),
        false => mentioned(mentions, bracketed.selector).map(Mention::text),
    })
}

/// `text`, one of the texts an alert quotes, with each reference a mention
/// of `mentions` stands for keyed by its whole selector, followed by `~2`,
/// `~3` and so on for another snapshot by that selector, and each other
/// `[[selector]]` escaped. It is code exactly where it was, whatever the
/// alert writes after it. Adds the mentions it keys to `quoted`.
pub fn quote(text: &str, mentions: &[Mention], quoted: &mut Vec<Mention>) -> String {
    let keys: Vec<(&str, String)> = (mentions.iter())
        .map(|mention| (mention.written.as_str(), quoted_key(mention, quoted)))
        .collect();
    let quoted = rendered_with(text, |bracketed| match bracketed.escaped {
        true => None,
        false => match keys
            .iter()
            .find(|(written, _)| *written == bracketed.selector)
        {
            Some((_, key)) => Some(format!("[[{key}]]")),
            None => Some(format!("\\{}", &text[bracketed.span.clone()])),
        },
    });
    paragraph_ended(fence_closed(quoted))
}

/// `quoted`, a text [`quote`] quoted, after `label`, which is [`plain`]:
/// on the same line when it is one line and the label leaves no backtick
/// unpaired, else in a block of its own, where Markdown reads its lines as
/// it does without the label.
pub fn labelled(label: &str, quoted: &str) -> String {
    let label = plain(label);
    match quoted.contains('\n') || backtick_unpaired(&label) {
        true => format!("{label}\n\n{quoted}"),
        false => format!("{label} {quoted}"),
    }
}

/// `text`, which an alert writes around the texts it quotes, with each
/// `[[selector]]` in it escaped, so that the alert's message holds a
/// reference only where a quoted text does.
pub fn plain(text: &str) -> String {
    rendered_with(text, |bracketed| match bracketed.escaped {
        true => None,
        false => Some(format!("\\{}", &text[bracketed.span.clone()])),
    })
}

/// `text`, ending its paragraph where a backtick in it pairs with none, so
/// that a backtick in the text after it cannot pair with that one and make
/// the references between them code.
fn paragraph_ended(text: String) -> String {
    match backtick_unpaired(&text) {
        true => format!("{text}\n\n"),
        false => text,
    }
}

fn backtick_unpaired(text: &str) -> bool {
    let mut in_block = false;
    pulldown_cmark::Parser::new(text).any(|event| match event {
        Event::Start(Tag::CodeBlock(_)) => {
            in_block = true;
            false
        }
        Event::End(TagEnd::CodeBlock) => {
            in_block = false;
            false
        }
        Event::Text(text) => !in_block && text.contains('`'),
        _ => false,
    })
}

/// `text`, closing the fenced code block it leaves open at its end, so that
/// a text quoted after it is no code.
fn fence_closed(mut text: String) -> String {
    let parser = pulldown_cmark::Parser::new(&text).into_offset_iter();
    let last_fenced = parser
        .filter_map(|(event, range)| match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => Some(range),
            _ => None,
        })
        .last();
    let Some(range) = last_fenced.filter(|range| range.end == text.len()) else {
        return text;
    };
    let block = &text[range];
    let opening = block.trim_start_matches(' ');
    let Some(mark) = opening.chars().next() else {
        return text;
    };
    let run = opening.len() - opening.trim_start_matches(mark).len();
    let mut lines = block.trim_end_matches('\n').lines();
    lines.next();
    let closing = lines.last().map(str::trim);
    if closing.is_some_and(|line| line.len() >= run && line.chars().all(|c| c == mark)) {
        return text;
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.extend(std::iter::repeat_n(mark, run));
    text
}

/// The key `mention` takes among `quoted`, which it joins unless an equal
/// snapshot did.
fn quoted_key(mention: &Mention, quoted: &mut Vec<Mention>) -> String {
    let whole = mention.selector.to_string();
    for occurrence in 1.. {
        let key = match occurrence {
            1 => whole.clone(),
            n => format!("{whole}~{n}"),
        };
        match quoted.iter().find(|known| known.written == key) {
            Some(known) if known.same_snapshot(mention) => return key,
            Some(_) => continue,
            None => {
                quoted.push(Mention {
                    written: key.clone(),
                    ..mention.clone()
                });
                return key;
            }
        }
    }
    unreachable!("some occurrence of a key is free")
}

impl Mention {
    fn same_snapshot(&self, other: &Self) -> bool {
        (self.selector == other.selector)
            && (self.entities == other.entities)
            && (self.total == other.total)
    }
}

fn rendered_with(text: &str, render: impl Fn(&Bracketed) -> Option<String>) -> String {
    let mut rendered = String::with_capacity(text.len());
    let mut copied = 0;
    for bracketed in shoal_selectors::bracketed_spans(text) {
        let Some(replacement) = render(&bracketed) else {
            continue;
        };
        rendered.push_str(&text[copied..bracketed.span.start]);
        rendered.push_str(&replacement);
        copied = bracketed.span.end;
    }
    rendered.push_str(&text[copied..]);
    rendered
}

fn mentioned<'a>(mentions: &[&'a Mention], selector: &str) -> Option<&'a Mention> {
    mentions
        .iter()
        .copied()
        .find(|mention| mention.written == selector)
}

#[cfg(test)]
mod tests;
