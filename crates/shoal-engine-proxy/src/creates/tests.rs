use hyper::Method;

use super::{Create, Created};

#[test]
fn creates_are_posts_to_create_paths_with_or_without_a_version() {
    let cases = [
        (Method::POST, "/containers/create", Some(Create::Container)),
        (
            Method::POST,
            "/v1.43/containers/create",
            Some(Create::Container),
        ),
        (Method::POST, "/v1.41/volumes/create", Some(Create::Volume)),
        (Method::POST, "/networks/create", Some(Create::Network)),
        (Method::GET, "/containers/create", None),
        (Method::POST, "/containers/abc/start", None),
        (Method::POST, "/vx/containers/create", None),
    ];
    for (method, path, expected) in cases {
        assert_eq!(Create::of(&method, path), expected, "{method} {path}");
    }
}

#[test]
fn a_container_create_names_its_container_and_named_volumes() {
    let body = br#"{
        "Image": "node:20",
        "HostConfig": {
            "Binds": ["act-env:/var/run/act", "/home/user/work:/home/user/work:rw"],
            "Mounts": [
                {"Type": "volume", "Source": "act-work", "Target": "/work"},
                {"Type": "volume", "Source": "", "Target": "/anonymous"},
                {"Type": "bind", "Source": "/tmp", "Target": "/tmp"}
            ]
        }
    }"#;
    let named = Create::Container
        .named(Some("name=job-7&platform="), body)
        .unwrap();
    assert_eq!(
        named,
        Created {
            containers: vec!["job-7".into()],
            volumes: vec!["act-env".into(), "act-work".into()],
            networks: vec![],
        }
    );
    assert!(!Create::Container.names_itself(&named));
}

#[test]
fn a_create_without_a_name_leaves_the_name_to_the_runtimes_answer() {
    let named = Create::Container.named(None, b"{}").unwrap();
    assert!(Create::Container.names_itself(&named));
    let answered = Create::Container.answered(br#"{"Id": "4f2a", "Warnings": []}"#);
    assert_eq!(answered.unwrap().containers, ["4f2a"]);

    let named = Create::Volume.named(None, b"{}").unwrap();
    assert!(Create::Volume.names_itself(&named));
    let answered = Create::Volume.answered(br#"{"Name": "0c1d", "Driver": "local"}"#);
    assert_eq!(answered.unwrap().volumes, ["0c1d"]);
}

#[test]
fn volume_and_network_creates_name_what_they_make() {
    let volume = Create::Volume.named(None, br#"{"Name": "cache"}"#).unwrap();
    assert_eq!(volume.volumes, ["cache"]);
    let network = Create::Network
        .named(None, br#"{"Name": "job-net"}"#)
        .unwrap();
    assert_eq!(network.networks, ["job-net"]);
    assert!(!Create::Network.names_itself(&network));
}

#[test]
fn a_create_whose_body_is_not_json_is_refused() {
    let error = Create::Network.named(None, b"name=job-net").unwrap_err();
    assert!(format!("{error:#}").contains("network create"), "{error:#}");
}
