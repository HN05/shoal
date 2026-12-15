use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use futures_util::future::BoxFuture;

use crate::{Attaches, Owner, Session, Start, agent::Agent, host::Sessions, sessions::Origin};

pub struct AgentHost {
    session: String,
    called: AtomicBool,
}

impl AgentHost {
    pub fn returning(session: &str) -> Self {
        Self {
            session: session.into(),
            called: AtomicBool::new(false),
        }
    }

    pub fn called(&self) -> bool {
        self.called.load(Ordering::SeqCst)
    }
}

impl Sessions for AgentHost {
    fn session_at<'a>(&'a self, _: &'a Origin) -> BoxFuture<'a, Result<Option<Session>>> {
        Box::pin(async { Ok(None) })
    }
}

impl Attaches for AgentHost {
    fn run_agent<'a>(
        &'a self,
        _: &'a Start<'a>,
        _: Owner<'a>,
        _: &'a Agent,
    ) -> BoxFuture<'a, Result<String>> {
        self.called.store(true, Ordering::SeqCst);
        Box::pin(async { Ok(self.session.clone()) })
    }

    fn launcher_program(&self) -> &'static str {
        "fixture"
    }
}
