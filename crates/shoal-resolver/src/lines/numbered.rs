use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{Alert, Sender};
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::status_lines::{
    AlertLine, ApprovalLine, Party, PostLine, ReviewLine, ThreadLine,
};
use shoal_protocol::threads::{Holder, Side, Thread, ThreadSpace};
use shoal_selectors::Selector;

use super::Describing;
use crate::daemon::Numbered;

impl Describing<'_> {
    pub(super) async fn thread(&self, number: ItemNumber) -> Result<ThreadLine> {
        Ok(self.thread_line(self.read_thread(number).await?))
    }

    pub(super) async fn post(&self, thread: ItemNumber, number: u32) -> Result<PostLine> {
        let read = self.read_thread(thread).await?;
        let post = (read.posts.iter())
            .find(|post| post.number == number)
            .with_context(|| format!("{} has no post {number}", thread.thread()))?;
        Ok(PostLine {
            from: self.sender_party(post.sender, post.space.as_ref()),
            text: (post.rendered_text().lines().next())
                .unwrap_or_default()
                .to_owned(),
        })
    }

    pub(super) async fn review(&self, workspace: &SpaceId, number: u32) -> Result<ReviewLine> {
        let review = match self
            .daemon
            .reviews()
            .numbered(self.caller, workspace, number)
            .await?
        {
            Numbered::Here(review) => review,
            Numbered::Absent => bail!("its workspace has no review{number}"),
            Numbered::Elsewhere => {
                bail!("another machine keeps its workspace; shoal view of it shows the review")
            }
        };
        Ok(ReviewLine {
            status: review.status(),
            workspace: review.workspace,
        })
    }

    /// The thread `number`, from the report of the machine that keeps it
    /// where another does.
    pub(crate) async fn read_thread(&self, number: ItemNumber) -> Result<Thread> {
        let reported = (self.graph.numbered_space(number.space))
            .and_then(|owner| owner.reported.as_ref().map(|reported| (owner, reported)));
        // A thread of this machine reads directly, which checks the caller
        // reads it, even where the caller reads none of its spaces.
        let thread = match reported {
            Some((owner, reported)) => (reported.threads.iter())
                .find(|thread| thread.number == number)
                .cloned()
                .with_context(|| format!("{} lists no thread {}", owner.name, number.item))?,
            None => {
                self.daemon
                    .numbered_items()
                    .thread(self.caller, number)
                    .await?
            }
        };
        Ok(thread)
    }

    pub(crate) fn thread_line(&self, thread: Thread) -> ThreadLine {
        ThreadLine {
            waiting_on: thread.awaits().map(|side| self.party_of(&thread, side)),
            resolved: (thread.resolution.as_ref()).map(|resolution| resolution.outcome.kind()),
            thread: thread.kind,
            name: thread.name,
        }
    }

    fn party_of(&self, thread: &Thread, side: Side) -> Party {
        match side {
            Side::Holder => match &thread.holder {
                Holder::User => Party::User,
                Holder::Space(space) => self.space_party(space),
            },
            Side::Opener => self.sender_party(thread.opener, thread.opener_space.as_ref()),
        }
    }

    fn sender_party(&self, sender: Sender, space: Option<&ThreadSpace>) -> Party {
        match (sender, space) {
            (Sender::Space, Some(space)) => self.space_party(space),
            (Sender::Shoal, _) => Party::Shoal,
            _ => Party::User,
        }
    }

    fn space_party(&self, space: &ThreadSpace) -> Party {
        let number = (space.number).or_else(|| Some(self.graph.space(&space.id)?.number));
        match number {
            Some(number) => Party::Space {
                selector: Selector::Space(number),
            },
            None => Party::Unnumbered {
                name: (space.name.as_ref())
                    .map_or_else(|| space.id.to_string(), ToString::to_string),
            },
        }
    }

    pub(super) async fn alert(&self, number: u64) -> Result<AlertLine> {
        let alerts = self.daemon.alerts().held(self.caller).await?;
        let received: Vec<&Alert> = (alerts.iter())
            .filter(|alert| alert.id.unsigned_abs() == number)
            .collect();
        let alert = (received.first()).with_context(|| format!("alert {number} is gone"))?;
        let from = match (alert.sender, alert.number) {
            (Sender::User, _) => Party::User,
            (Sender::Shoal, _) => Party::Shoal,
            (Sender::Space, Some(space)) => Party::Space {
                selector: Selector::Space(space),
            },
            (Sender::Space, None) => Party::Unnumbered {
                name: (alert.space.as_ref()).map_or_else(String::new, ToString::to_string),
            },
        };
        Ok(AlertLine {
            from,
            to: received
                .iter()
                .map(|alert| recipient_party(alert))
                .collect(),
            read: received.iter().all(|alert| alert.read),
            message: (alert.rendered_message().lines().next())
                .unwrap_or_default()
                .to_owned(),
        })
    }

    pub(super) async fn approval(&self, number: ItemNumber) -> Result<ApprovalLine> {
        let reported = (self.graph.numbered_space(number.space))
            .and_then(|owner| owner.reported.as_ref().map(|reported| (owner, reported)));
        // A request of this machine reads directly, since it outlives the
        // space that made it.
        let request = match reported {
            Some((owner, reported)) => (reported.approvals.iter())
                .find(|request| request.number == number)
                .cloned()
                .with_context(|| {
                    format!("{} lists no approval request {}", owner.name, number.item)
                })?,
            None => self.daemon.numbered_items().approval(number).await?,
        };
        Ok(ApprovalLine {
            name: request.name,
            status: request.status,
        })
    }
}

fn recipient_party(alert: &Alert) -> Party {
    match &alert.recipient {
        None => Party::User,
        Some(recipient) => match recipient.number {
            Some(number) => Party::Space {
                selector: Selector::Space(number),
            },
            None => Party::Unnumbered {
                name: recipient.label(),
            },
        },
    }
}
