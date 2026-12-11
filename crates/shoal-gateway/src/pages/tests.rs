use super::*;

#[test]
fn the_approval_names_a_web_client_by_its_host_and_escapes_what_it_shows() {
    let client: ClientId = "https://quay.example.com".parse().unwrap();
    let page = approval(&client, "<HN05>", "token\"", "/approve");
    assert!(
        page.contains("Allow quay.example.com to act as you"),
        "{page}"
    );
    assert!(page.contains("&lt;HN05&gt;"), "{page}");
    assert!(page.contains(r#"value="token&quot;""#), "{page}");
}

#[test]
fn the_approval_names_a_native_app_by_its_id() {
    let client: ClientId = "com.example.quay".parse().unwrap();
    let page = approval(&client, "HN05", "token", "/approve");
    assert!(
        page.contains("Allow com.example.quay to act as you"),
        "{page}"
    );
}
