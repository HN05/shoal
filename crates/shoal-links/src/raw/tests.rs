use shoal_daemon_base::callers::Caller;
use shoal_forge::test_support::Server;
use shoal_protocol::{protocol::ItemContext, space_names::SpaceSelector};

use crate::stand_in::fixture::Fixture;

#[tokio::test]
async fn agents_download_from_their_forge_as_their_account() {
    let server = Server::start(|_| {
        let png = vec!["Content-Type: image/png".to_owned()];
        (200, png, b"PNG".to_vec())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"github\"\nagent_token = \"agent\"\n");
    let mut fixture = Fixture::new(&config).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let workspace = fixture.workspace("workspace", "download").await;
    let caller = Caller::of_space(workspace.id.clone());
    let context = ItemContext::space(SpaceSelector::id(&workspace.id)).into();
    let download = |url| (fixture.links).forge_download(&fixture.daemon, &context, url, &caller);

    let url = format!("http://{host}/user-attachments/assets/abc");
    let downloaded = download(&url).await.unwrap();
    assert_eq!(downloaded.content_type.as_deref(), Some("image/png"));
    assert_eq!(downloaded.bytes, b"PNG");
    download("https://example.com/shot.png").await.unwrap_err();
    let received = server.received();
    assert_eq!(received.len(), 1, "{received:?}");
    assert_eq!(received[0].line, "GET /user-attachments/assets/abc");
    assert_eq!(received[0].header("Authorization"), Some("Bearer agent"));
}
