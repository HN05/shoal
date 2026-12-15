use super::*;

#[test]
fn services_list_each_published_port_once_from_either_format() {
    let line = r#"{"Service":"db","State":"running","Publishers":[{"URL":"0.0.0.0","TargetPort":5432,"PublishedPort":49200,"Protocol":"tcp"},{"URL":"::","TargetPort":5432,"PublishedPort":49200,"Protocol":"tcp"},{"URL":"","TargetPort":5433,"PublishedPort":0,"Protocol":"tcp"}]}"#;
    let cache = r#"{"Service":"cache","State":"exited","Publishers":null}"#;
    let expected = vec![
        ContainerService {
            service: "db".into(),
            state: "running".into(),
            ports: vec![PublishedPort {
                target: 5432,
                published: 49200,
                protocol: "tcp".into(),
            }],
        },
        ContainerService {
            service: "cache".into(),
            state: "exited".into(),
            ports: Vec::new(),
        },
    ];
    let lines = format!("{line}\n{}\n", cache.replace("null", "[]"));
    assert_eq!(parse_services(&lines).unwrap(), expected);
    let array = format!("[{line},{}]", cache.replace("null", "[]"));
    assert_eq!(parse_services(&array).unwrap(), expected);
    assert_eq!(parse_services("").unwrap(), []);
}

#[test]
fn a_project_name_is_the_workspace_id_in_compose_spelling() {
    let id = SpaceId::from("3F2a-9C.x");
    assert_eq!(project_name(&id), "shoal-3f2a-9cx");
}

#[cfg(target_os = "linux")]
async fn client_groups(launcher: &[OsString]) -> (String, String) {
    let compose = Compose {
        runtime: ContainerRuntime::Docker,
        project: "shoal-test",
        space: &SpaceId::from("test"),
        launcher,
        file: None,
        ports: Vec::new(),
    };
    let mut client = Command::new("/bin/sh");
    client.args([
        "-c",
        "cat /proc/$$/cgroup; echo CHILD; cat /proc/self/cgroup; exit",
    ]);
    let output = compose.run(client, TIMEOUT).await.unwrap();
    let (client, child) = output.split_once("CHILD").unwrap();
    (client.trim().to_owned(), child.trim().to_owned())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn without_a_launcher_client_and_child_keep_the_parent_group() {
    let parent = std::fs::read_to_string("/proc/self/cgroup").unwrap();
    let (client, child) = client_groups(&[]).await;
    assert_eq!(client, parent.trim());
    assert_eq!(child, client);
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires a live systemd user manager and the installed work slice"]
async fn client_and_child_share_the_workspace_scope_in_the_task_slice() {
    let launcher = [
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--collect",
        "--expand-environment=no",
        "--slice=shoal-work-task.slice",
        "--",
    ]
    .map(OsString::from);
    let (client, child) = client_groups(&launcher).await;
    assert!(
        client.contains("/shoal-work-task.slice/shoal-test-"),
        "{client}"
    );
    assert_eq!(child, client);
}
