use super::*;

fn id(text: &str) -> EntryId {
    EntryId::parse(text).unwrap()
}

#[test]
fn a_lookup_reads_its_keys_in_lowercase_and_its_version() {
    let route = route(
        &Method::GET,
        "/_apis/artifactcache/cache",
        Some("keys=Deps-Linux%2Cdeps-&version=abc"),
    );
    assert_eq!(
        route,
        Some(Route::Find {
            keys: vec!["deps-linux".into(), "deps-".into()],
            version: "abc".into(),
        })
    );
}

#[test]
fn each_request_on_an_entry_names_it() {
    let base = "/_apis/artifactcache";
    assert_eq!(
        route(&Method::POST, &format!("{base}/caches"), None),
        Some(Route::Reserve)
    );
    assert_eq!(
        route(&Method::PATCH, &format!("{base}/caches/7"), None),
        Some(Route::Upload(id("7")))
    );
    assert_eq!(
        route(&Method::POST, &format!("{base}/caches/7"), None),
        Some(Route::Commit(id("7")))
    );
    assert_eq!(
        route(&Method::GET, &format!("{base}/artifacts/7"), None),
        Some(Route::Download(id("7")))
    );
    assert_eq!(
        route(&Method::POST, &format!("{base}/clean"), None),
        Some(Route::Clean)
    );
}

#[test]
fn another_path_or_an_id_out_of_range_has_no_route() {
    assert_eq!(
        route(&Method::GET, "/_apis/artifactcache/artifacts/0", None),
        None
    );
    assert_eq!(
        route(&Method::GET, "/_apis/artifactcache/artifacts/7/x", None),
        None
    );
    assert_eq!(
        route(&Method::DELETE, "/_apis/artifactcache/caches/7", None),
        None
    );
    assert_eq!(route(&Method::GET, "/other", None), None);
}

#[test]
fn a_chunk_starts_where_its_range_says() {
    assert_eq!(chunk_start("bytes 1024-2047/*"), Some(1024));
    assert_eq!(chunk_start("items 0-1/*"), None);
}
