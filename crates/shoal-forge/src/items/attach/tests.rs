use std::path::PathBuf;

use super::*;
use crate::items::attach::Attachments;

fn attachment(path: &str, alt: Option<&str>) -> Attachment {
    Attachment {
        path: PathBuf::from(path),
        alt: alt.map(str::to_owned),
    }
}

#[test]
fn embedding_replaces_references_and_appends_the_rest() {
    let attachments = [
        attachment("/t/a.png", Some("given")),
        attachment("/t/b.png", None),
        attachment("/t/c.mp4", None),
    ];
    let body = "Before ![shown](</t/a.png>) and ![](/t/b.png).\n";
    let embedded = embed(body, &attachments, |index, alt| {
        format!("[{alt}|{}]", attachments[index].name())
    });
    assert_eq!(
        embedded,
        "Before [shown|a.png] and [b.png|b.png].\n\n[c.mp4|c.mp4]"
    );
    let only = embed("", &attachments[..1], |_, alt| alt.to_owned());
    assert_eq!(only, "given");
}

#[test]
fn forges_keep_uploads_per_repository_item_or_comment() {
    let png = attachment("/t/a b.png", None);
    let video = attachment("/t/c.mp4", None);
    let ledger = attachment("/t/ledger.tsv", None);
    let gitlab = ForgeRepo::parse("git@gitlab.com:group/repo.git").unwrap();
    let request = gitlab
        .kind()
        .upload(&gitlab, Holder::Repository, &png, None)
        .unwrap();
    assert_eq!(request.endpoint, "projects/group%2Frepo/uploads");
    assert_eq!(request.upload.unwrap().field, Some("file"));
    assert_eq!(
        gitlab.kind().markup(&video, "c", "/uploads/x/c.mp4"),
        "![c](/uploads/x/c.mp4)"
    );
    assert_eq!(
        gitlab
            .kind()
            .markup(&ledger, "ledger.tsv", "/uploads/x/ledger.tsv"),
        "[ledger.tsv](/uploads/x/ledger.tsv)"
    );

    let github = ForgeRepo::parse("git@github.com:team/repo.git").unwrap();
    assert!(
        github
            .kind()
            .upload(&github, Holder::Repository, &png, None)
            .is_err()
    );
    let request = github
        .kind()
        .upload(&github, Holder::Repository, &png, Some(42))
        .unwrap();
    assert_eq!(
        request.endpoint,
        "https://uploads.github.com/user-attachments/assets?name=a%20b.png&content_type=image%2Fpng&repository_id=42"
    );
    assert_eq!(request.upload.unwrap().field, None);
    assert_eq!(github.kind().markup(&png, "a [b]", "u"), "![a b](u)");
    assert_eq!(github.kind().markup(&ledger, "a [b]", "u"), "[a b](u)");

    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    assert!(
        forgejo
            .kind()
            .upload(&forgejo, Holder::Repository, &png, None)
            .is_err()
    );
    assert_eq!(forgejo.kind().markup(&ledger, "ledger", "u"), "[ledger](u)");
}

#[tokio::test]
async fn uploads_are_checked_where_the_forge_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    std::fs::write(&path, "png").unwrap();
    let files = [Attachment { path, alt: None }];
    let account = Account::default();
    let gitlab = ForgeRepo::parse("git@gitlab.com:group/repo.git").unwrap();
    assert!(!gitlab.check_uploads(&account, &files).await.unwrap());
    let bitbucket = ForgeRepo::parse("git@bitbucket.org:team/repo.git").unwrap();
    assert!(!bitbucket.check_uploads(&account, &[]).await.unwrap());
    assert!(bitbucket.check_uploads(&account, &files).await.is_err());
}

#[test]
fn embedding_leaves_images_in_code_as_text() {
    let attachments = [attachment("/t/a.png", None)];
    let embedded = embed("Use `![](/t/a.png)`.", &attachments, |_, alt| {
        alt.to_owned()
    });
    assert_eq!(embedded, "Use `![](/t/a.png)`.\n\na.png");
}
