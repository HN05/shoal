use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use agent_sessions::{Body, Event, EventKind, Page, TokenUsage};
use shoal_protocol::{
    time::UnixTime,
    transcripts::events::{FileIdentity, SessionEvents, SessionPage},
};

#[derive(Debug, Clone, Default)]
pub(crate) struct Transcript {
    files: BTreeMap<PathBuf, FileEntries>,
    subagent_files: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, Default)]
struct FileEntries {
    entries: Vec<Entry>,
    calls: BTreeMap<String, usize>,
    usage: Option<TokenUsage>,
    last_at: Option<UnixTime>,
    held: Option<Held>,
    orphans: BTreeMap<String, CallResult>,
}

#[derive(Debug, Clone)]
struct Held {
    identity: FileIdentity,
    from: u64,
    to: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct EarlierPage<'a> {
    pub(crate) file: &'a Path,
    pub(crate) identity: &'a FileIdentity,
    pub(crate) page: Page,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) at: Option<UnixTime>,
    pub(crate) kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum EntryKind {
    Prompt(String),
    Reply(String),
    Thinking(String),
    Error(String),
    Call(Call),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Call {
    pub(crate) name: String,
    pub(crate) input: Body,
    pub(crate) result: Option<CallResult>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CallResult {
    pub(crate) output: Body,
    pub(crate) failed: bool,
}

impl Transcript {
    /// Take the events of a file's records: after those it holds of the
    /// file, or in their place when the file was written anew, or when
    /// they start past where those end. The records between are then
    /// those of earlier pages.
    pub(crate) fn apply(&mut self, events: SessionEvents) {
        let held = self.files.get(&events.file);
        if events.reset || held.is_some_and(|held| held.ends_before(events.from)) {
            self.files.remove(&events.file);
        }
        self.note_subagents(&events.events);
        let file = self.files.entry(events.file).or_default();
        let held = file.held.get_or_insert(Held {
            identity: events.identity,
            from: events.from,
            to: events.to,
        });
        held.to = events.to;
        for event in events.events {
            file.push(event);
        }
    }

    pub(crate) fn prepend(&mut self, page: SessionPage) {
        self.note_subagents(&page.events);
        if let Some(file) = self.files.get_mut(&page.file)
            && file.ends_before_held(&page)
        {
            file.prepend(page);
        }
    }

    pub(crate) fn earlier(&self) -> impl Iterator<Item = EarlierPage<'_>> {
        (self.files.iter())
            .filter(|(path, _)| !self.subagent_files.contains(*path))
            .filter_map(|(path, file)| {
                let held = file.held.as_ref()?;
                Some(EarlierPage {
                    file: path,
                    identity: &held.identity,
                    page: Page::of(held.from).before()?,
                })
            })
    }

    fn note_subagents(&mut self, events: &[Event]) {
        let subagents = events.iter().filter_map(|event| match &event.kind {
            EventKind::Subagent { transcript, .. } => transcript.clone(),
            _ => None,
        });
        self.subagent_files.extend(subagents);
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.own_files().flat_map(|file| &file.entries)
    }

    pub(crate) fn usage(&self) -> Option<&TokenUsage> {
        self.own_files()
            .filter_map(|file| file.usage.as_ref())
            .last()
    }

    fn own_files(&self) -> impl Iterator<Item = &FileEntries> {
        (self.files.iter())
            .filter(|(path, _)| !self.subagent_files.contains(*path))
            .map(|(_, file)| file)
    }
}

impl FileEntries {
    fn ends_before(&self, offset: u64) -> bool {
        self.held.as_ref().is_some_and(|held| held.to < offset)
    }

    fn ends_before_held(&self, page: &SessionPage) -> bool {
        (self.held.as_ref()).is_some_and(|held| {
            held.identity == page.identity && Page::of(held.from).before() == Some(page.page)
        })
    }

    fn prepend(&mut self, page: SessionPage) {
        let Some(held) = &mut self.held else {
            return;
        };
        let mut earlier = Self::of_page(page.events, held.from);
        held.from = page.page.start();
        for (id, result) in std::mem::take(&mut self.orphans) {
            earlier.answer(&id, result);
        }
        self.put_first(earlier);
    }

    fn of_page(events: Vec<Event>, held_from: u64) -> Self {
        let mut entries = Self::default();
        for event in events.into_iter().rev() {
            if event.offset < held_from {
                entries.push(event);
            }
        }
        entries
    }

    fn put_first(&mut self, mut earlier: Self) {
        let shift = earlier.entries.len();
        earlier.entries.append(&mut self.entries);
        self.entries = earlier.entries;
        for index in self.calls.values_mut() {
            *index += shift;
        }
        self.calls.extend(earlier.calls);
        self.orphans = earlier.orphans;
        self.usage = self.usage.take().or(earlier.usage);
    }

    fn push(&mut self, event: Event) {
        let at = (event.timestamp.as_deref())
            .and_then(UnixTime::from_rfc3339)
            .or(self.last_at);
        self.last_at = at;
        let kind = match event.kind {
            EventKind::UserMessage { text } => EntryKind::Prompt(text),
            EventKind::AssistantText { text } => EntryKind::Reply(text),
            EventKind::Thinking { text } if !text.trim().is_empty() => EntryKind::Thinking(text),
            EventKind::Error { message } => EntryKind::Error(message),
            EventKind::ToolCall { id, name, input } => {
                self.calls.insert(id, self.entries.len());
                EntryKind::Call(Call {
                    name,
                    input,
                    result: None,
                })
            }
            EventKind::ToolResult {
                id,
                output,
                is_error,
            } => {
                let failed = is_error;
                return self.answer(&id, CallResult { output, failed });
            }
            EventKind::Usage(usage) => {
                self.usage = Some(usage);
                return;
            }
            EventKind::Thinking { .. }
            | EventKind::Subagent { .. }
            | EventKind::Other { .. }
            | EventKind::Unreadable { .. } => return,
        };
        let key = self.key(&event.file, event.offset);
        self.entries.push(Entry { key, at, kind });
    }

    /// Give the call `id` its result. The result of a call an earlier page
    /// holds waits for that page.
    fn answer(&mut self, id: &str, result: CallResult) {
        let entry = (self.calls.get(id)).and_then(|index| self.entries.get_mut(*index));
        match entry {
            Some(Entry {
                kind: EntryKind::Call(call),
                ..
            }) => call.result = Some(result),
            _ => {
                self.orphans.insert(id.to_owned(), result);
            }
        }
    }

    fn key(&self, file: &Path, offset: u64) -> String {
        let record = format!("session:{}:{offset}:", file.display());
        let earlier = (self.entries.iter().rev())
            .take_while(|entry| entry.key.starts_with(&record))
            .count();
        format!("{record}{earlier}")
    }
}

#[cfg(test)]
mod tests;
