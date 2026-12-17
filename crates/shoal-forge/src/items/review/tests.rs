use super::*;

fn submission(drafts: &[&str], requests: &[&str]) -> Submission {
    let post = |endpoint: &&str| {
        Request::new(
            shoal_forge_types::raw::HttpMethod::Post,
            (*endpoint).into(),
            None,
        )
    };
    Submission {
        drafts: drafts.iter().map(post).collect(),
        requests: requests.iter().map(post).collect(),
    }
}

struct Scripted {
    failing: &'static str,
    sent: std::cell::RefCell<Vec<String>>,
}

impl Exchange for Scripted {
    async fn exchange(&self, request: &Request) -> Result<Value> {
        let line = format!("{} {}", request.method.as_str(), request.endpoint);
        self.sent.borrow_mut().push(line);
        anyhow::ensure!(request.endpoint != self.failing, "{} failed", self.failing);
        Ok(serde_json::json!({ "id": self.sent.borrow().len() }))
    }

    fn discard(&self, draft: &Value) -> Result<Request> {
        let endpoint = format!("drafts/{}", draft["id"]);
        Ok(Request::new(
            shoal_forge_types::raw::HttpMethod::Delete,
            endpoint,
            None,
        ))
    }
}

async fn send(submission: Submission, failing: &'static str) -> (Submitted, Vec<String>) {
    let forge = Scripted {
        failing,
        sent: Default::default(),
    };
    let submitted = submission.send(&forge).await;
    (submitted, forge.sent.into_inner())
}

#[tokio::test]
async fn a_failure_before_publishing_deletes_the_drafts_created() {
    let (submitted, sent) = send(submission(&["d", "e", "f"], &["publish"]), "e").await;
    assert_eq!(sent, ["POST d", "POST e", "DELETE drafts/1"]);
    assert!(!submitted.published);
    assert_eq!(submitted.failure.unwrap().to_string(), "e failed");

    let (submitted, sent) = send(submission(&["d"], &["publish", "approve"]), "publish").await;
    assert_eq!(sent, ["POST d", "POST publish", "DELETE drafts/1"]);
    assert!(!submitted.published);
}

/// A forge whose answer to `lost` never arrives.
struct Lost {
    lost: &'static str,
}

impl Exchange for Lost {
    async fn exchange(&self, request: &Request) -> Result<Value> {
        if request.endpoint == self.lost {
            let interrupted = crate::transport::resend::Transient::Interrupted("timed out".into());
            return Err(interrupted.into());
        }
        anyhow::bail!("{} refused", request.endpoint)
    }

    fn discard(&self, _: &Value) -> Result<Request> {
        anyhow::bail!("no drafts")
    }
}

#[tokio::test]
async fn a_publishing_request_whose_answer_was_lost_is_unanswered() {
    let lost = |endpoint| async move {
        let submitted = submission(&[], &[endpoint])
            .send(&Lost { lost: "publish" })
            .await;
        let failure = submitted.failure.expect("the request fails");
        failure
            .downcast_ref::<crate::items::action::Unanswered>()
            .is_some()
    };
    assert!(lost("publish").await);
    assert!(!lost("refused").await);
}

#[tokio::test]
async fn a_failure_after_publishing_keeps_what_was_posted() {
    let (submitted, sent) = send(submission(&["d"], &["publish", "approve"]), "approve").await;
    assert_eq!(sent, ["POST d", "POST publish", "POST approve"]);
    assert!(submitted.published);
    assert_eq!(submitted.responses.len(), 2);
    assert!(submitted.failure.is_some());

    let (submitted, sent) = send(submission(&[], &["a", "b"]), "none").await;
    assert_eq!(sent, ["POST a", "POST b"]);
    assert!(submitted.published && submitted.failure.is_none());
}

#[tokio::test]
async fn a_verdict_is_refused_to_the_account_that_opened_the_pr() {
    use crate::test_support::Server;
    use shoal_forge_types::backends::ForgeKind;

    let server = Server::start(|request| {
        let body = match request.line.split_whitespace().nth(1) {
            Some("/api/v1/user") => serde_json::json!({"login": "Agent"}),
            Some("/api/v1/repos/team/repo/pulls/7") => serde_json::json!({
                "number": 7, "title": "Fix", "state": "open", "user": {"login": "agent"},
                "head": {"ref": "topic", "sha": "a".repeat(40)}, "base": {"ref": "main"},
            }),
            _ => serde_json::json!({
                "number": 8, "title": "Fix", "state": "open", "user": {"login": "someone"},
                "head": {"ref": "topic", "sha": "b".repeat(40)}, "base": {"ref": "main"},
            }),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let repo = crate::test_support::repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = crate::test_support::agent_on(&server, "agent");
    let own = repo.verdict_head(&account, PullNumber::new(7));
    let error = own.await.unwrap_err();
    assert_eq!(error.downcast_ref::<OwnPull>().unwrap().login, "Agent");
    let other = repo.verdict_head(&account, PullNumber::new(8));
    assert_eq!(other.await.unwrap().unwrap().as_str(), "b".repeat(40));

    let received = server.received().len();
    let anonymous = Account::default();
    let missing = repo.verdict_head(&anonymous, PullNumber::new(8));
    assert!(missing.await.is_err());
    assert_eq!(server.received().len(), received);
}

#[tokio::test]
async fn a_review_of_an_earlier_commit_names_it_and_places_comments_on_its_diff() {
    use crate::test_support::Server;
    use shoal_forge_types::backends::ForgeKind;
    use shoal_forge_types::items::review::{LineComment, Side};

    let (head, earlier) = ("b".repeat(40), "c".repeat(40));
    let listed = serde_json::json!([{"sha": earlier, "commit": {"message": "Fix"}}]);
    let server = Server::start(move |request| {
        let body = match request.line.split_whitespace().nth(1) {
            Some(path) if path.starts_with("/api/v1/repos/team/repo/pulls/8/commits") => {
                listed.clone()
            }
            Some("/api/v1/repos/team/repo/pulls/8/reviews") => serde_json::json!({"id": 3}),
            _ => serde_json::json!({
                "number": 8, "title": "Fix", "state": "open", "user": {"login": "someone"},
                "head": {"ref": "topic", "sha": "b".repeat(40)}, "base": {"ref": "main"},
            }),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let repo = crate::test_support::repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = crate::test_support::agent_on(&server, "agent");
    let base = CommitId::from("a".repeat(40));
    let patch = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,2 @@\n a\n+b\n";
    let of = |commit: &str| ReviewedCommit {
        commit: CommitId::from(commit),
        merge_base: base.clone(),
        target: base.clone(),
        patch: patch.into(),
    };
    let mut review = NewReview {
        verdict: ReviewVerdict::Comment,
        body: "Summary".into(),
        comments: vec![LineComment {
            path: "a.rs".into(),
            line: 2,
            side: Side::New,
            body: "Why?".into(),
        }],
        commit: None,
        of: Some(of(&earlier)),
    };
    let number = PullNumber::new(8);
    repo.submit_review(&account, number, &review).await.unwrap();
    let received = server.received();
    let posted = received
        .iter()
        .find(|request| request.line.starts_with("POST"))
        .expect("the review was posted");
    let body: Value = serde_json::from_str(&posted.body).unwrap();
    assert_eq!(body["commit_id"], earlier, "{body}");
    assert_eq!(body["comments"][0]["new_position"], 2, "{body}");

    review.of = Some(of(&head.replace('b', "d")));
    let refused = repo.submit_review(&account, number, &review);
    let error = refused
        .await
        .err()
        .expect("the commit is refused")
        .to_string();
    assert!(error.contains("push it first"), "{error}");
    let posts = server
        .received()
        .iter()
        .filter(|request| request.line.starts_with("POST"))
        .count();
    assert_eq!(posts, 1);
}
