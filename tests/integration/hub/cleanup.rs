use super::{
    directory::{join, listed, machine, workspace},
    routing::scope_of,
    support::{
        fixture::{Base, home},
        printed,
        wait::wait_for,
    },
};
use serde_json::json;
use std::path::Path;

#[test]
fn machine_cleanup_empties_only_the_destination_caches_and_reports_free_space() {
    let hub = machine(true, "app");
    let config = "[env]\nGOCACHE = '{cache.go}'\n[caches.go]\nscope = 'shared'\n";
    let laptop = Base::start(home(), "", "tools", &[(".shoal.toml", config)]);
    let id = join(&laptop, &hub, "laptop");
    let work = workspace(&laptop, "one");
    let env = laptop.ok(&["internal", "env", &work]);
    let cache = Path::new(env["GOCACHE"].as_str().unwrap());
    std::fs::write(cache.join("entry"), vec![1; 8192]).unwrap();
    let cleanup = |flag| {
        hub.ok(&[
            "cleanup",
            "caches",
            "--machine",
            "laptop",
            "--repo",
            "tools",
            flag,
        ])
    };
    let preview = cleanup("--dry-run");
    assert!(cache.join("entry").exists());
    assert_eq!(
        preview["recovery"]["plan"]["machine"]["id"], id,
        "{preview}"
    );
    assert_eq!(preview["caches"][0]["caches"], json!(["go"]), "{preview}");
    let unconfirmed = hub.run(&["cleanup", "caches", "--machine", "laptop"]);
    assert!(!unconfirmed.status.success(), "{}", printed(&unconfirmed));
    let mut redirected = preview["recovery"]["plan"].clone();
    redirected["machine"]["id"] = json!("different");
    let refused = hub.request(json!({"clean_machine": {
        "machine": "laptop", "resource": "caches", "confirmed": redirected
    }}));
    assert!(
        refused.to_string().contains("destination changed"),
        "{refused}"
    );
    assert!(cache.join("entry").exists());
    let result = cleanup("--yes");
    assert_eq!(result["dry_run"], false, "{result}");
    assert_eq!(result["caches"][0]["outcome"], "emptied", "{result}");
    assert!(
        result["recovery"]["disks"][0]["free_bytes"].is_u64(),
        "{result}"
    );
    assert!(!cache.exists());
    let remaining = cleanup("--dry-run");
    assert_eq!(remaining["caches"], json!([]), "{remaining}");
}

#[test]
fn a_repository_free_orchestrator_controls_outputs_but_cannot_administer_caches() {
    let config = "[machine.hub]\nenabled = true\nlisten = '127.0.0.1:0'\n[agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";
    let hub = Base::start(home(), config, "app", &[]);
    let laptop = machine(false, "other");
    let id = join(&laptop, &hub, "laptop");
    let there = workspace(&laptop, "there");
    listed(&hub, &there, &id);
    hub.ok(&[
        "start",
        "--mode",
        "orchestrate",
        "--agent",
        "pi",
        "--name",
        "fleet",
        "--permission",
        "admin=deny",
    ]);
    let chat = hub.id("fleet");
    let token = scope_of(&hub, &chat);
    let mut command = hub.command();
    command.env("SHOAL_SCOPE_TOKEN", &token);
    let preview = hub.ok_from(
        &mut command,
        &["cleanup", "outputs", "--machine", "laptop", "--dry-run"],
    );
    assert_eq!(preview["outputs"][0]["id"], there, "{preview}");
    let refused = hub.request_as(
        json!({"clean_machine": {"machine":"laptop", "resource":"caches"}}),
        Some(&token),
    );
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(refused.to_string().contains("admin"), "{refused}");
}

#[test]
fn an_uncontrolled_remote_workspace_is_omitted_and_refused_by_id() {
    let hub = machine(true, "app");
    let laptop = machine(false, "other");
    let id = join(&laptop, &hub, "laptop");
    let there = workspace(&laptop, "there");
    listed(&hub, &there, &id);
    let token = scope_of(&hub, &workspace(&hub, "caller"));
    let preview = |outputs| {
        hub.request_as(
            json!({"clean_machine": {"machine":"laptop","resource":{"outputs":outputs}}}),
            Some(&token),
        )
    };
    let all = preview(json!([]));
    assert_eq!(all["data"]["outputs"], json!([]), "{all}");
    let refused = preview(json!([there]));
    assert!(
        matches!(refused["type"].as_str(), Some("error" | "outside_reach")),
        "{refused}"
    );
}

#[test]
fn offline_cleanup_never_falls_back_to_the_callers_machine() {
    let hub = machine(true, "app");
    let mut laptop = machine(false, "other");
    let id = join(&laptop, &hub, "laptop");
    laptop.daemon.kill();
    wait_for("the hub to report the disconnect", || {
        let listing = hub.ok(&["network", "ls"]);
        listing["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|member| member["id"] == id && member["connected"] == false)
            .then_some(())
    });
    let output = hub.run(&["cleanup", "outputs", "--machine", "laptop", "--yes"]);
    assert!(!output.status.success(), "{}", printed(&output));
    let message = printed(&output).to_string();
    assert!(message.contains("offline"), "{message}");
}
