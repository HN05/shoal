use std::{fs, path::PathBuf};

use serde_json::Value;

use super::{
    directory::{give_origin, hub_machine, join, workspace},
    routing::{ready_at, scope_of},
    support::{
        fixture::{Base, home},
        git, git_with_identity, install_test_script, printed,
        wait::wait_for,
    },
};

const AGENT: &str = "[agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";

const SETUP: &str = "#!/bin/sh\nprintf '%s' \"$SETUP_MARK\" > .setup-ran\n";

struct Machines {
    hub: Base,
    laptop: Base,
    home: String,
}

/// The hub's repository sets up each worktree, and its space `home` works in
/// one with an unpushed commit, a changed file, an untracked one and an
/// ignored one.
fn machines() -> Machines {
    let config = format!("{AGENT}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n");
    let hub = Base::start(home(), &config, "app", &[]);
    install_test_script(hub.repo.join("setup.sh"), SETUP);
    fs::write(hub.repo.join(".gitignore"), ".setup-ran\nignored.txt\n").unwrap();
    fs::write(hub.repo.join(".shoal.toml"), "setup.command = 'setup.sh'\n").unwrap();
    git(&hub.repo, &["add", "."]);
    git_with_identity(&hub.repo, &["commit", "-q", "-m", "setup"]);
    give_origin(&hub);
    let env = [("SETUP_MARK", "laptop")];
    let laptop = Base::start_with_env(home(), (AGENT, &env), "notes", &[]);
    join(&laptop, &hub, "laptop");
    let home = workspace(&hub, "home");
    ready_at(&laptop, &home, &hub_machine(&hub));
    let path = home_path(&hub, &home);
    fs::write(path.join("committed.txt"), "committed\n").unwrap();
    git(&path, &["add", "committed.txt"]);
    git_with_identity(&path, &["commit", "-q", "-m", "Unpushed"]);
    fs::write(path.join("committed.txt"), "changed\n").unwrap();
    fs::write(path.join("untracked.txt"), "new\n").unwrap();
    fs::write(path.join("ignored.txt"), "stays\n").unwrap();
    Machines { hub, laptop, home }
}

fn home_path(hub: &Base, home: &str) -> PathBuf {
    hub.space(home)["path"].as_str().unwrap().into()
}

/// The reader `shoal start --read` places on the laptop.
fn reader_on_laptop(machines: &Machines) -> String {
    let repo = machines.hub.repo.to_str().unwrap();
    let placed = ["start", repo, "--machine", "laptop"];
    let read = ["--read", &machines.home];
    let agent = ["--agent", "pi", "--wait", "--json"];
    let args = [&placed[..], &read[..], &agent[..]].concat();
    let started = machines.hub.run(&args);
    assert!(started.status.success(), "{}", printed(&started));
    let mut shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let reader = shown.next().unwrap().unwrap();
    let warnings = reader["warnings"].as_array();
    assert!(warnings.is_none_or(Vec::is_empty), "{reader}");
    reader["space"]["id"].as_str().unwrap().to_owned()
}

/// The replica the reader reads, once its setup ran.
fn set_up_replica(machines: &Machines, reader: &str) -> Value {
    let reads = |accessor: &Value| accessor["id"] == reader && accessor["works_there"] != true;
    wait_for("the replica's setup", || {
        let listed = machines.laptop.ok(&["worktree", "ls"]);
        let replica = (listed.as_array().unwrap().iter())
            .find(|listed| (listed["accessors"].as_array().into_iter().flatten()).any(reads))?;
        let path = PathBuf::from(replica["worktree"]["path"].as_str()?);
        path.join(".setup-ran").exists().then(|| replica.clone())
    })
}

#[test]
fn a_reader_on_another_machine_reads_a_replica_of_the_home_s_files_set_up_there() {
    let machines = machines();
    let home = home_path(&machines.hub, &machines.home);

    let reader = reader_on_laptop(&machines);

    let replica = set_up_replica(&machines, &reader);
    let path = PathBuf::from(replica["worktree"]["path"].as_str().unwrap());
    assert_ne!(path, home);
    let head = git(&home, &["rev-parse", "HEAD"]);
    assert_eq!(git(&path, &["rev-parse", "HEAD"]), head);
    let read = |name: &str| fs::read_to_string(path.join(name)).ok();
    assert_eq!(read("committed.txt").as_deref(), Some("changed\n"));
    assert_eq!(read("untracked.txt").as_deref(), Some("new\n"));
    assert_eq!(read("ignored.txt"), None);
    assert_eq!(read(".setup-ran").as_deref(), Some("laptop"));
    let accesses = machines.laptop.space(&reader)["accesses"].clone();
    let reached = (accesses.as_array().into_iter().flatten())
        .any(|access| access["worktree"]["path"] == path.to_str().unwrap());
    assert!(reached, "{accesses}");
}

#[test]
fn an_agent_started_in_a_space_on_another_machine_reads_a_replica() {
    let machines = machines();
    let desk = workspace(&machines.laptop, "desk");

    let placed = ["start", "--in", &desk, "--read", &machines.home];
    let args = [&placed[..], &["--agent", "pi", "--json"][..]].concat();
    let started = machines.laptop.run(&args);

    assert!(started.status.success(), "{}", printed(&started));
    let replica = set_up_replica(&machines, &desk);
    let path = PathBuf::from(replica["worktree"]["path"].as_str().unwrap());
    let read = fs::read_to_string(path.join("untracked.txt"));
    assert_eq!(read.ok().as_deref(), Some("new\n"));
}

#[test]
fn readers_that_start_at_once_on_one_machine_share_one_replica() {
    let machines = machines();

    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| reader_on_laptop(&machines));
        let second = reader_on_laptop(&machines);
        (first.join().unwrap(), second)
    });

    let replica = set_up_replica(&machines, &first);
    let accessors = replica["accessors"].as_array().unwrap();
    assert!(
        accessors.iter().any(|accessor| accessor["id"] == second),
        "{replica}"
    );
}

#[test]
fn a_replica_goes_with_the_release_of_the_last_space_with_access_to_it() {
    let machines = machines();
    let reader = reader_on_laptop(&machines);
    let replica = set_up_replica(&machines, &reader);
    let path = PathBuf::from(replica["worktree"]["path"].as_str().unwrap());
    let number = format!("w{}", replica["worktree"]["number"]);

    // The release waits out the post-setup step of the replica's preparation.
    wait_for("the replica's release", || {
        let release = ["worktree", "release", &number, "-s", &reader];
        let released = machines.laptop.run(&release);
        let preparing = String::from_utf8_lossy(&released.stderr).contains("is preparing");
        let ok = released.status.success();
        assert!(ok || preparing, "{}", printed(&released));
        ok.then_some(())
    });

    wait_for("the replica's removal", || (!path.exists()).then_some(()));
    let home = home_path(&machines.hub, &machines.home);
    assert_eq!(
        fs::read_to_string(home.join("untracked.txt")).unwrap(),
        "new\n"
    );
}

/// The number of the home's worktree, which names it on both machines.
fn numbered(machines: &Machines) -> String {
    worktree_of(&machines.hub, &machines.home)
}

/// The worktree `space` works in, as `base` numbers it.
fn worktree_of(base: &Base, space: &str) -> String {
    let listed = base.ok(&["worktree", "ls"]);
    let works = |accessor: &Value| accessor["id"] == space && accessor["works_there"] == true;
    let worktree = (listed.as_array().unwrap().iter())
        .find(|listed| (listed["accessors"].as_array().into_iter().flatten()).any(works))
        .unwrap_or_else(|| panic!("{space} works in none of {listed}"));
    format!("w{}", worktree["worktree"]["number"])
}

/// The path of the replica `selector` names on the laptop.
fn laptop_replica(machines: &Machines, selector: &str) -> PathBuf {
    let listed = machines.laptop.ok(&["worktree", "ls"]);
    let number: u64 = selector[1..].parse().unwrap();
    let replica = (listed.as_array().unwrap().iter())
        .find(|listed| listed["worktree"]["number"] == number)
        .unwrap_or_else(|| panic!("no {selector} on the laptop: {listed}"));
    PathBuf::from(replica["worktree"]["path"].as_str().unwrap())
}

fn has_home_files(path: &std::path::Path) -> bool {
    fs::read_to_string(path.join("untracked.txt")).is_ok_and(|text| text == "new\n")
}

#[test]
fn a_joining_machine_s_worktrees_get_numbers_no_other_machine_s_have() {
    let machines = machines();
    let desk = workspace(&machines.laptop, "desk");

    let home = numbered(&machines);
    wait_for("the desk's own number", || {
        (worktree_of(&machines.laptop, &desk) != home).then_some(())
    });
    let found = machines
        .laptop
        .run(&["worktree", "read", &home, "-s", &desk]);
    assert!(found.status.success(), "{}", printed(&found));
    assert!(has_home_files(&laptop_replica(&machines, &home)));
}

#[test]
fn cd_enters_a_replica_of_a_worktree_whose_home_is_another_machine() {
    let machines = machines();
    let home = numbered(&machines);

    let entered = machines.laptop.ok(&["cd", &home]);

    let replica = laptop_replica(&machines, &home);
    assert_eq!(
        entered["enters"]["path"],
        replica.to_str().unwrap(),
        "{entered}"
    );
    assert!(has_home_files(&replica));
}

#[test]
fn edit_opens_the_user_s_replica_of_a_worktree_whose_home_is_another_machine() {
    let machines = machines();
    let home = numbered(&machines);

    let edited = (machines.laptop.command())
        .env_remove("VISUAL")
        .env("EDITOR", "printf %s")
        .args(["edit", &home])
        .output()
        .unwrap();

    assert!(edited.status.success(), "{}", printed(&edited));
    let replica = laptop_replica(&machines, &home);
    assert_eq!(
        String::from_utf8_lossy(&edited.stdout),
        replica.to_str().unwrap()
    );
}

#[test]
fn a_space_writes_a_replica_until_its_home_is_removed_while_the_machine_was_offline() {
    let mut machines = machines();
    let home = numbered(&machines);
    let desk = workspace(&machines.laptop, "desk");
    let write = ["worktree", "write", &home, "-s", &desk];
    let written = machines.laptop.run(&write);
    assert!(written.status.success(), "{}", printed(&written));
    let replica = set_up_replica(&machines, &desk);
    let path = PathBuf::from(replica["worktree"]["path"].as_str().unwrap());

    let left = home_path(&machines.hub, &machines.home);
    let Machines {
        hub,
        laptop,
        home: space,
    } = &mut machines;
    hub.ok(&["stop", space]);
    laptop.restart_after(|| {
        let removed = hub.run(&["worktree", "rm", &home]);
        assert!(removed.status.success(), "{}", printed(&removed));
        wait_for("the home's removal", || (!left.exists()).then_some(()));
    });

    wait_for("the replica's removal", || (!path.exists()).then_some(()));
    let alerts = machines.laptop.ok(&["alert", "list", "--space", &desk]);
    let told = (alerts.as_array().unwrap().iter()).any(|alert| alert["kind"] == "read_ended");
    assert!(told, "{alerts}");
}

#[test]
fn a_start_to_write_a_worktree_placed_on_another_machine_works_in_a_replica() {
    let machines = machines();
    let home = numbered(&machines);

    let start = ["start", "--write", &home, "--machine", "laptop"];
    let args = [&start[..], &["--agent", "pi", "--wait", "--json"][..]].concat();
    let started = machines.hub.run(&args);
    assert!(started.status.success(), "{}", printed(&started));

    let mut shown = serde_json::Deserializer::from_slice(&started.stdout).into_iter::<Value>();
    let started = shown.next().unwrap().unwrap();
    let writer = started["id"].as_str().unwrap();
    let path = laptop_replica(&machines, &home);
    let space = machines.laptop.space(writer);
    assert_eq!(space["path"], path.to_str().unwrap(), "{space}");
    assert!(has_home_files(&path));
}

#[test]
fn setup_finds_a_worktree_on_its_home_machine() {
    let machines = machines();
    let path = home_path(&machines.hub, &machines.home);
    fs::remove_file(path.join(".setup-ran")).unwrap();

    let set_up = machines.laptop.run(&["setup", &numbered(&machines)]);

    assert!(set_up.status.success(), "{}", printed(&set_up));
    assert!(path.join(".setup-ran").exists());
}

#[test]
fn setup_of_a_worktree_the_user_holds_runs_on_its_home_machine() {
    let machines = machines();
    let repo = machines.hub.repo.to_str().unwrap();
    let added = machines
        .hub
        .ok(&["worktree", "add", "held", "--repo", repo]);
    let path = PathBuf::from(added["path"].as_str().unwrap());
    let listed = machines.hub.ok(&["worktree", "ls"]);
    let number = (listed.as_array().unwrap().iter())
        .find(|listed| listed["worktree"]["path"] == added["path"])
        .map(|listed| listed["worktree"]["number"].clone())
        .unwrap_or_else(|| panic!("{listed}"));
    let worktree = format!("w{number}");
    let home = hub_machine(&machines.hub);

    for on in [&[][..], &["--machine", &home][..]] {
        fs::remove_file(path.join(".setup-ran")).unwrap();
        wait_for("the setup of the held worktree", || {
            let set_up = machines.laptop.run(&[&["setup", &worktree], on].concat());
            let ok = set_up.status.success();
            // Until the hub lists the new worktree.
            let unlisted = String::from_utf8_lossy(&set_up.stderr).contains("no worktree");
            assert!(ok || unlisted, "{}", printed(&set_up));
            ok.then_some(())
        });
        assert!(path.join(".setup-ran").exists());
    }

    fs::write(path.join("setup.sh"), "#!/bin/sh\nexit 1\n").unwrap();
    let failed = machines.laptop.run(&["setup", &worktree]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success());
    assert!(
        stderr.contains(&format!("shoal setup {worktree} --machine")),
        "{stderr}"
    );
}

#[test]
fn a_start_its_worktrees_home_refuses_registers_no_repository_here() {
    let machines = machines();
    let home = numbered(&machines);
    let desk = workspace(&machines.laptop, "desk");
    let before = machines.laptop.ok(&["repo", "ls"]);

    let mut start = machines.laptop.command();
    start.env("SHOAL_SCOPE_TOKEN", scope_of(&machines.laptop, &desk));
    start.args(["start", "--write", &home, "--machine", "laptop"]);
    let refused = machines
        .laptop
        .output(start.args(["--agent", "pi", "--json"]));

    assert!(!refused.status.success());
    let said = printed(&refused).to_string();
    let refusal = format!("worktree {} is outside this space's scope", &home[1..]);
    assert!(said.contains(&refusal), "{said}");
    assert_eq!(machines.laptop.ok(&["repo", "ls"]), before);
}
