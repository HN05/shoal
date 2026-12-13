//! Chats whose agents run in the test process, as their wrappers would
//! register and track them.
use crate::daemon::scope::Caller;
use anyhow::{Context as _, Result};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_spaces::chats::NewSpaceRecord;

use crate::{daemon::Manager, model::Space};

impl Manager {
    /// Record the chat `name` in the repository's checkout, at the top, with
    /// its agent running.
    pub async fn start_chat(
        self: &std::sync::Arc<Self>,
        repository: crate::repository::Selector,
        name: SpaceName,
        agent: crate::agent::Agent,
        origin: Option<crate::sessions::Origin>,
    ) -> Result<Space> {
        let new = NewSpaceRecord {
            pooled: None,
            disposable: false,
            priority: None,
            narrowing: Default::default(),
            name,
            agent,
            mode: crate::model::chat_mode(),
            origin: origin.clone(),
            parent: shoal_ids::space_ids::SpaceId::root(),
        };
        let chat = self
            .spaces
            .record_space_without_worktree(&**self, Some(repository), new)
            .await?;
        self.run_chat_agent(chat, origin).await
    }

    /// [`Self::start_chat`] in the repository of the workspace `workspace`
    /// names, which must be ready, as a reader of its worktree.
    #[cfg(test)]
    pub async fn start_reader(
        self: &std::sync::Arc<Self>,
        workspace: &SpaceSelector,
        name: SpaceName,
        agent: crate::agent::Agent,
        origin: Option<crate::sessions::Origin>,
    ) -> Result<Space> {
        let workspace = self.spaces.readable_worktree(&**self, workspace).await?;
        let new = NewSpaceRecord {
            pooled: None,
            disposable: false,
            priority: None,
            narrowing: Default::default(),
            name,
            agent,
            mode: crate::model::chat_mode(),
            origin: origin.clone(),
            parent: shoal_ids::space_ids::SpaceId::root(),
        };
        let repository = Some(workspace.repository_id().into());
        let mut chat = (self
            .spaces
            .record_space_without_worktree(&**self, repository, new))
        .await?;
        let read = [SpaceSelector::id(&workspace.id)];
        chat.accesses = self.spaces.read(&**self, &chat.id, &read).await?;
        self.run_chat_agent(chat, origin).await
    }

    /// Run the agent of `chat` as its execution at `origin`, as its wrapper
    /// registers and tracks it, and return the chat running it. Asked to
    /// stop, the agent ends its processes and exits, as its wrapper stops
    /// it, first saving itself for `shoal resume` when the stop asks that.
    pub(crate) async fn run_chat_agent(
        self: &std::sync::Arc<Self>,
        chat: Space,
        origin: Option<crate::sessions::Origin>,
    ) -> Result<Space> {
        let place = origin.map(|origin| crate::daemon::places::ExecutionPlace {
            origin,
            agent: true,
        });
        let request = crate::daemon::executions::ExecutionRequest {
            place,
            agent: true,
            ..Default::default()
        };
        let selector = SpaceSelector::id(&chat.id);
        let kind = crate::daemon::executions::ExecutionKind::Command;
        let mut started = (self.agents.begin_execution_placed(
            &**self,
            &selector,
            None,
            kind,
            Caller::root(),
            request,
        ))
        .await?;
        let agent = shoal_protocol::executions::TrackedAgent {
            name: chat.agent.clone().context("the chat names no agent")?,
            model: Default::default(),
            mode: chat.agent_mode(),
            narrowing: chat.narrowing,
            new_session: false,
        };
        let id = started.plan.id.clone();
        let running = std::time::Duration::ZERO;
        (self
            .agents
            .track_agent(&**self, &id, &agent, &chat.id, &chat.name, true, running))
        .await;
        let (manager, space) = (self.clone(), chat.id.clone());
        tokio::spawn(async move {
            if started.stop.wait_for(|stop| *stop).await.is_ok() {
                let request = manager.agents.stop_request(&id).await;
                if let Some(request) = request.filter(|request| request.saves(true)) {
                    use crate::execution::recovery::{self, RecordExt};
                    let stage = shoal_protocol::executions::Stage::Stopped;
                    let record = recovery::Record::new(&agent, Some(&request.cause), stage, None);
                    (manager
                        .agents
                        .seed_saved_record(&*manager, &space, &id, record, None))
                    .await
                    .unwrap();
                }
                manager.agents.end_test_execution(&*manager, id).await;
            }
        });
        self.spaces
            .find_space(&chat.id)
            .await?
            .context("the chat was removed")
    }
}
