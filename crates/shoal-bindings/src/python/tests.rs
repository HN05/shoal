use serde_json::json;
use shoal_daemon::test_daemon::TestDaemon;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::{
    document::Document,
    test_support::{document, manifest_dir, post_params, serve_sessions},
};

fn rendered(params: serde_json::Value) -> BTreeMap<String, String> {
    let document = Document::parse(&document(params, json!({}))).unwrap();
    files(&Model::build(&document).unwrap()).unwrap()
}

fn file<'a>(files: &'a BTreeMap<String, String>, name: &str) -> &'a str {
    &files[&format!("{PACKAGE}/{name}")]
}

#[test]
fn a_write_takes_its_target_by_position_and_the_rest_by_keyword() {
    let params = json!([
        {"name": "thread", "schema": {"type": "string"}, "required": true},
        {"name": "text", "schema": {"type": "string"}, "required": true},
        {"name": "from", "schema": {"type": "string"}},
    ]);

    let files = rendered(params);

    let threads = file(&files, "threads.py");
    let expected = "def post(\n    thread: str,\n    *,\n    text: str,\n    from_: Optional[str] = None,\n\
        ) -> None:\n    \"\"\"Post in a thread.\"\"\"\n    return _runtime.call(\n        \
        \"shoal/threads/post\",\n        [\n            (\"thread\", str, thread),\n            \
        (\"text\", str, text),\n            (\"from\", Optional[str], from_),\n        ],\n        \
        None,\n        write=True,\n    )\n";
    assert!(threads.contains(expected), "{threads}");
}

#[test]
fn a_read_takes_the_handler_of_its_notifications_and_no_write_mark() {
    let files = rendered(post_params());

    let subscriptions = file(&files, "subscriptions.py");
    assert!(
        subscriptions
            .contains("    on_update: Callable[[SubscriptionUpdate], None],\n) -> None:\n"),
        "{subscriptions}"
    );
    assert!(
        subscriptions.contains(
            "        notification=(\"shoal/subscriptions/update\", SubscriptionUpdate, on_update),\n    )\n"
        ),
        "{subscriptions}"
    );
}

#[test]
fn a_tagged_member_carries_its_tag_after_its_required_fields() {
    let files = rendered(post_params());

    let types = file(&files, "types.py");
    let expected = "class UpdateChanged:\n    _tag = (\"kind\", \"changed\")\n    record: Record\n    \
        kind: Literal[\"changed\"] = \"changed\"\n";
    assert!(types.contains(expected), "{types}");
    assert!(
        types.contains("Update = Union[UpdateChanged, UpdateEnded]\n"),
        "{types}"
    );
    assert!(
        types.contains(
            "class UpdateKind(str, enum.Enum):\n    CHANGED = \"changed\"\n    ENDED = \"ended\"\n"
        ),
        "{types}"
    );
}

#[test]
fn a_subject_that_takes_a_generated_modules_name_is_refused() {
    let mut document: serde_json::Value =
        serde_json::from_str(&document(post_params(), json!({}))).unwrap();
    document["methods"][0]["name"] = "shoal/types/post".into();
    let model = Model::build(&Document::parse(&document.to_string()).unwrap()).unwrap();

    let error = files(&model).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "subject types",
            "its module takes the name of a generated module"
        )
    );
}

#[test]
fn two_values_of_one_name_are_refused() {
    let values = ["false-positive".to_owned(), "false_positive".to_owned()];

    let error = members("enum Outcome", &values).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "enum Outcome",
            "false-positive and false_positive both name FALSE_POSITIVE"
        )
    );
}

#[test]
fn the_embedded_list_names_every_file_of_the_package() {
    let files = rendered(post_params());

    let embedded = &files[EMBEDDED];
    let package: Vec<&String> = (files.keys())
        .filter(|path| path.ends_with(".py"))
        .collect();
    assert!(
        embedded.contains(&format!("[(&str, &str); {}]", package.len())),
        "{embedded}"
    );
    assert!(
        embedded.contains("    (\"rpc/threads.py\", include_str!(\"shoal/rpc/threads.py\")),\n"),
        "{embedded}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bindings_call_an_isolated_session() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("first").await;
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let socket = root.path().join("rpc.sock");
    serve_sessions(&daemon, &socket);
    let space = SpaceSelector::Number(workspace.number).to_string();

    for script in ["test_session.py", "test_live_session.py"] {
        let socket = socket.as_os_str().to_owned();
        let output = run_python(script, &[socket, space.clone().into()]).await;

        assert!(output.status.success(), "{script}: {}", printed(&output));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_session_runtime_handles_a_scripted_shoal_rpc() {
    let server = manifest_dir().join("src/python/tests/scripted_server.py");

    let output = run_python("test_runtime.py", &[server.into_os_string()]).await;

    assert!(output.status.success(), "{}", printed(&output));
}

/// Run the test script `script` with the package's directory and `arguments`.
async fn run_python(script: &str, arguments: &[std::ffi::OsString]) -> std::process::Output {
    let package = manifest_dir().join("../shoal-core/src/python");
    let script = manifest_dir().join("src/python/tests").join(script);
    tokio::process::Command::new("python3")
        .args(["-B", "-I"])
        .arg(script)
        .arg(package)
        .args(arguments)
        .output()
        .await
        .unwrap()
}

fn printed(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
