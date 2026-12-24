//! Turns the queue's comments on a PR into the activity its space hears, on
//! whichever machine reads the PR, so that what an agent hears does not
//! depend on the machine that drives the queue.
use shoal_daemon_base::log;
use shoal_forge::{activity::view::ViewRequests, updates::Snapshot};
use shoal_forge_types::ForgeRepo;

use crate::{
    Links,
    merge_queue::comments::{carries_marker, notice},
};

impl Links {
    /// Has each comment the queue wrote on the PR that `snapshot` read
    /// reported by its text in place of the count of new comments. Without
    /// the user's login for the forge, this machine cannot tell the queue's
    /// comments from anyone's, and counts them.
    pub(crate) async fn tell_queue_comments(&self, forge: &ForgeRepo, snapshot: &mut Snapshot) {
        if !(snapshot.comment_texts()).any(|(_, body)| carries_marker(body)) {
            return;
        }
        let Some(queue) = self.queue_login(forge).await else {
            return;
        };
        snapshot.tell_comments(|author, body| notice(author, body, &queue));
    }

    async fn queue_login(&self, forge: &ForgeRepo) -> Option<String> {
        let login = forge.remembered_login(&self.forges.user_account()).await;
        login.unwrap_or_else(|error| {
            log!("merge queue comments on {}: {error:#}", forge.host);
            None
        })
    }
}
