use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_forge_types::items::link::LinkKind;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::{Unlinked, issue, issue::Claim, pr};
use shoal_protocol::model::{Relation, SpaceLinks};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Links;
use crate::scope::Caller;

#[derive(Default)]
pub(crate) struct NothingLinked {
    pub(crate) relinking: Option<std::sync::Arc<tokio::sync::Barrier>>,
    pub(crate) issues: TakenIssues,
}

#[derive(Default)]
pub(crate) enum TakenIssues {
    #[default]
    Unsupplied,
    Recorded(SetIssues),
    Refused,
}

pub(crate) type SetIssues =
    std::sync::Arc<std::sync::Mutex<Vec<(SpaceSelector, ItemInput, Claim)>>>;

impl Links for NothingLinked {
    fn issue_registrations<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<issue::Registration>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn pr_registration<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<pr::Registration>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn link_related_run<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        run: &'a ItemRef,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Links::link_related_run(&Absent, selector, run, caller)
    }

    fn relink_space<'a>(
        &'a self,
        _: &'a SpaceId,
        _: &'a SpaceLinks,
        _: &'a Caller,
    ) -> BoxFuture<'a, Vec<String>> {
        Box::pin(async {
            if let Some(relinking) = &self.relinking {
                relinking.wait().await;
                relinking.wait().await;
            }
            Vec::new()
        })
    }

    fn relate_subject<'a>(
        &'a self,
        id: &'a SpaceId,
        url: ItemRef,
        title: Option<String>,
        claim: Claim,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        Links::relate_subject(&Absent, id, url, title, claim)
    }

    fn set_issue<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        input: &'a ItemInput,
        title_and_claim: (Option<String>, Claim),
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        match &self.issues {
            TakenIssues::Unsupplied => {
                Links::set_issue(&Absent, selector, input, title_and_claim, caller)
            }
            TakenIssues::Recorded(issues) => {
                let set = (selector.clone(), input.clone(), title_and_claim.1);
                issues.lock().unwrap().push(set);
                Box::pin(async { Ok(Vec::new()) })
            }
            TakenIssues::Refused => {
                Box::pin(async { anyhow::bail!("another space works the issue") })
            }
        }
    }

    fn set_issue_in<'a>(
        &'a self,
        (id, repository): (&'a SpaceId, &'a RepositoryId),
        input: &'a ItemInput,
        title_and_claim: (Option<String>, Claim),
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        match &self.issues {
            TakenIssues::Unsupplied => {
                let space_in = (id, repository);
                Links::set_issue_in(&Absent, space_in, input, title_and_claim, caller)
            }
            TakenIssues::Recorded(issues) => {
                let set = (SpaceSelector::id(id), input.clone(), title_and_claim.1);
                issues.lock().unwrap().push(set);
                Box::pin(async { Ok(Vec::new()) })
            }
            TakenIssues::Refused => {
                Box::pin(async { anyhow::bail!("another space works the issue") })
            }
        }
    }

    fn check_new_plan<'a>(
        &'a self,
        url: &'a ItemRef,
        parent: &'a SpaceId,
        claim: Claim,
    ) -> BoxFuture<'a, Result<()>> {
        Links::check_new_plan(&Absent, url, parent, claim)
    }

    fn check_new_issue_claim<'a>(
        &'a self,
        url: &'a ItemRef,
        parent: &'a SpaceId,
        claim: Claim,
    ) -> BoxFuture<'a, Result<()>> {
        Links::check_new_issue_claim(&Absent, url, parent, claim)
    }

    fn set_pr<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        action: pr::Action,
    ) -> BoxFuture<'a, Result<()>> {
        Links::set_pr(&Absent, selector, action)
    }

    fn unlink_items<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        relation: Relation,
        kind: Option<LinkKind>,
        input: Option<&'a ItemInput>,
    ) -> BoxFuture<'a, Result<Unlinked>> {
        Links::unlink_items(&Absent, selector, relation, kind, input)
    }
}
