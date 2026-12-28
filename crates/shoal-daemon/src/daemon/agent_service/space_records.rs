//! The spaces' records.
use shoal_agents::daemon::{Done, Ready, SpaceRecords, SpaceStatus, Steps, Waiting};

use super::AgentRecords;
use crate::{
    config::{modes::ModeName, permissions::PermissionsConfig},
    daemon::{approvals, progress, ready_marks, spaces, threads, tree},
    state::WorkspaceState,
};
use anyhow::Result;
use shoal_daemon_base::alerts::Refused;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::Post;
use shoal_spaces::daemon::Restarting;
use shoal_store::operations::OperationId;
use shoal_store::{Read, State, Write};
use std::collections::{HashMap, HashSet};

impl SpaceRecords for AgentRecords {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest> {
        shoal_spaces::admission_inputs::interests().into()
    }

    fn opened_chat(&self, tx: &Write<'_>, entry: &str, chat: &SpaceId) {
        progress::opened_chat(tx, entry, chat)
    }
    fn progress(&self, state: &State, id: &SpaceId) -> Option<shoal_protocol::progress::Progress> {
        progress::current(state, id)
    }

    fn selected_space(&self, state: &State, selector: &SpaceSelector) -> Result<Option<SpaceId>> {
        spaces::selected(state, selector)
    }

    fn parent_ids(&self, state: &State) -> HashMap<SpaceId, SpaceId> {
        tree::parent_ids(state)
    }

    fn alert_refusal(&self, state: &State, id: &SpaceId) -> Option<Refused> {
        match shoal_store::spaces::facts(state, id) {
            None => Some(Refused::Absent(id.clone())),
            Some(space) if space.state == Some(WorkspaceState::Removing) => Some(Refused::Removing),
            Some(_) => None,
        }
    }

    fn removal_settled(&self, state: &State, id: &SpaceId) -> bool {
        shoal_spaces::removed_operations::settled(state, id)
    }

    fn space_done(&self, state: &State, id: &SpaceId) -> bool {
        spaces::done::is_done(state, id)
    }

    fn done_interests(&self) -> Vec<shoal_store::watches::Interest> {
        vec![spaces::done::done_interest()]
    }

    fn record_space_mode(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        mode: &ModeName,
        narrowing: &PermissionsConfig,
    ) -> Result<()> {
        spaces::records::record_mode(db, id, mode, narrowing)
    }

    fn conversion_restarts(
        &self,
        state: &State,
        id: &SpaceId,
        conversion: OperationId,
        execution: &ExecutionId,
    ) -> Result<bool> {
        let restarting = Restarting {
            conversion,
            execution: execution.clone(),
        };
        crate::daemon::conversions::pending::restarts(state, id, &restarting)
    }

    fn switching_agent(&self, state: &State, id: &SpaceId) -> bool {
        shoal_spaces::conversions::pending::switching_agent(state, id)
    }

    fn converting_to_workspaces(&self, state: &State) -> HashSet<SpaceId> {
        let converting = shoal_spaces::conversions::pending::converting_to_workspaces(state);
        converting.into_iter().collect()
    }

    fn conversion_interests(&self) -> Vec<shoal_store::watches::Interest> {
        vec![shoal_spaces::conversions::pending::converting_interest()]
    }

    fn moving_spaces(&self, state: &State) -> HashSet<SpaceId> {
        shoal_spaces::spaces::export::records::taken::moving_spaces(state)
    }

    fn writing_their_worktrees(&self, state: &State) -> HashSet<SpaceId> {
        shoal_spaces::accesses::records::writing_their_worktrees(state)
    }

    fn status_interests(&self, id: &SpaceId) -> Vec<shoal_store::watches::Interest> {
        let mut interests = Vec::from(spaces::status::terminal_interests(id));
        interests.extend(threads::user_turn_interests(id));
        interests.push(approvals::request_interest(id));
        interests
    }

    fn space_status(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        pushing: &dyn Fn(&str) -> bool,
    ) -> Result<Option<SpaceStatus>> {
        let Some(name) = shoal_store::space_records::name_of(db.state(), id) else {
            return Ok(None);
        };
        Ok(Some(SpaceStatus {
            name: name.to_string(),
            thread: threads::newest_waiting_for_user(db, id)?.map(|thread| Waiting {
                number: thread.number,
                about: first_line(
                    &(thread.last_turn()).map_or_else(|| thread.name.clone(), Post::rendered_text),
                ),
            }),
            approval: approvals::oldest_for_user(db, id, pushing)?.map(|request| Waiting {
                number: request.number,
                about: request.subject(),
            }),
            done: spaces::done::recorded(db.state(), id).map(|completion| Done {
                summary: completion.summary,
            }),
            ready: (ready_marks::list(db.state(), id)?.into_iter().next()).map(|mark| Ready {
                item_url: mark.url.map(|url| url.url().to_owned()),
            }),
            progress: progress::current(db.state(), id).map_or_else(Steps::default, |progress| {
                Steps {
                    done: progress.done(),
                    total: progress.steps.len(),
                    line: progress.status,
                }
            }),
        }))
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}
