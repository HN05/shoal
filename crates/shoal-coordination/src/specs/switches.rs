use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{Action, Picks, Replay};

use crate::edits::destination::{Assignment, EditCheck, EditThread, RemoteThread};

mod tests;

#[derive(Serialize, Deserialize, PartialEq)]
struct Spec {
    selected: Selection,
    checking: Selection,
    reply: Reply,
    chosen: Selection,
    assigned: Selection,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tag", content = "value")]
enum Selection {
    NoThread,
    Local,
    FirstRemote,
    SecondRemote,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tag", content = "value")]
enum Reply {
    #[default]
    Waiting,
    Open,
    Stale,
    Offline,
}

#[derive(Default)]
struct Code {
    selected: Option<EditThread>,
    checking: Option<RemoteThread>,
    reply: Reply,
    assigned: Option<EditThread>,
}

impl Selection {
    fn thread(self) -> Option<EditThread> {
        match self {
            Self::NoThread => None,
            Self::Local => Some(EditThread::Local(1)),
            Self::FirstRemote => Some(EditThread::Remote(RemoteThread::sample())),
            Self::SecondRemote => Some(EditThread::Remote(RemoteThread {
                space_id: "second".into(),
                ..RemoteThread::sample()
            })),
        }
    }

    fn of(thread: &Option<EditThread>) -> Self {
        match thread {
            None => Self::NoThread,
            Some(EditThread::Local(_)) => Self::Local,
            Some(EditThread::Remote(remote)) => Self::remote(remote),
        }
    }

    fn remote(remote: &RemoteThread) -> Self {
        if remote == &RemoteThread::sample() {
            Self::FirstRemote
        } else {
            Self::SecondRemote
        }
    }
}

fn observe(code: &Code) -> Spec {
    let selected = Selection::of(&code.selected);
    Spec {
        selected,
        checking: match &code.checking {
            Some(remote) => Selection::remote(remote),
            None => Selection::NoThread,
        },
        reply: code.reply,
        chosen: selected,
        assigned: Selection::of(&code.assigned),
    }
}

fn commit(code: &mut Code, _: &Picks) -> Result<()> {
    let remote = code.checking.take().context("no check in progress")?;
    let check = match std::mem::take(&mut code.reply) {
        Reply::Waiting => bail!("no reply yet"),
        Reply::Open => EditCheck::Open(remote),
        Reply::Stale => EditCheck::Stale(remote),
        Reply::Offline => EditCheck::Unavailable,
    };
    code.assigned = match check.assignment(code.selected.clone()) {
        Assignment::Assign(thread) => Some(thread),
        Assignment::Clear => {
            code.selected = None;
            None
        }
        Assignment::Skip => None,
    };
    Ok(())
}

fn replay() -> Replay<Code, Spec> {
    let actions: [(&str, Action<Code>); 5] = [
        ("init", |code, _| {
            *code = Code::default();
            Ok(())
        }),
        ("switch", |code, picks| {
            code.selected = picks.get::<Selection>("choice")?.thread();
            code.assigned = None;
            Ok(())
        }),
        ("check", |code, _| {
            let Some(EditThread::Remote(remote)) = &code.selected else {
                bail!("no remote thread selected")
            };
            code.checking = Some(remote.clone());
            Ok(())
        }),
        ("response", |code, picks| {
            code.reply = picks.get("result")?;
            Ok(())
        }),
        ("commit", commit),
    ];
    Replay::new(Code::default, observe, actions)
}
