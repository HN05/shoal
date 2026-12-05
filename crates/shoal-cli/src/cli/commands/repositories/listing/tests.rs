use std::path::Path;

use shoal_protocol::test_support;

use super::*;

#[test]
fn each_repository_here_leads_with_its_number() {
    let mut web = test_support::repository("web", Path::new("/src/web"));
    web.number = 12.into();
    let mut app = test_support::repository("app", Path::new("/src/app"));
    app.number = 3.into();
    app.shared_url = Some("https://example.test/app.git".into());

    let rows = rows(
        &[Listed::Here(web), Listed::Here(app)],
        Palette::stdout(true),
    );

    assert_eq!(rows, ["12  web  /src/web", "3   app  /src/app  shared"]);
}
