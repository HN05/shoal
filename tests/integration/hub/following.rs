//! Following an agent's session on another machine: its machine streams the
//! bytes of the session's files through the hub as the agent's tool writes
//! them.
use std::{fs, io::Write as _, path::PathBuf, process::Stdio};

use shoal_client::{
    connection::{Connector, Daemon},
    transcripts::{Followed, SessionFollow, follow_session, read_session_file},
};
use shoal_protocol::{space_names::SpaceSelector, transcripts::FollowStart};

use super::{
    directory::{join, listed, machine, workspace},
    numbers::reroute,
    support::{
        fixture::{Base, home},
        printed, shoal_binary,
        wait::wait_for,
    },
};

/// A laptop's workspace whose agent reported the session `followed`, as
/// Claude Code's hooks do, with the path the laptop keeps its transcript
/// at.
struct Session {
    laptop: Base,
    laptop_id: String,
    space: String,
    transcript: PathBuf,
}

/// A laptop whose `claude` agent reports its session as Claude Code's
/// hooks do.
fn start_laptop() -> Base {
    Base::start(
        home(),
        "[agents.claude]\ncommand = ['sh', './agent.sh']\n",
        "app",
        &[],
    )
}

/// A new workspace on `laptop` whose agent reported the session
/// `followed`, by ID, with the path of its transcript.
fn session_on(laptop: &Base) -> (String, PathBuf) {
    let space = workspace(laptop, "followed");
    let path = PathBuf::from(
        laptop.ok(&["status", &space])["workspace"]["path"]
            .as_str()
            .unwrap(),
    );
    fs::write(
        path.join("agent.sh"),
        format!(
            "printf '{{\"session_id\":\"followed\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n",
            shoal_binary()
        ),
    )
    .unwrap();
    let started = laptop.output(
        laptop
            .command()
            .args(["start", "--in", &space, "--here", "--agent", "claude"])
            .stdin(Stdio::null()),
    );
    assert!(started.status.success(), "{}", printed(&started));
    let transcript = laptop
        .root
        .path()
        .join(".claude/projects/-app/followed.jsonl");
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(&transcript, first_turn()).unwrap();
    (space, transcript)
}

/// The hub and a laptop joined to it, with [`Session`] there that the hub
/// lists.
fn laptop_session(hub: &Base) -> Session {
    let laptop = start_laptop();
    let laptop_id = join(&laptop, hub, "laptop");
    let (space, transcript) = session_on(&laptop);
    listed(hub, &space, &laptop_id);
    Session {
        laptop,
        laptop_id,
        space,
        transcript,
    }
}

/// The transcript's first line, longer than one frame carries, so that it
/// comes in several.
fn first_turn() -> Vec<u8> {
    format!("{{\"turn\":1,\"text\":\"{}\"}}\n", "x".repeat(100_000)).into_bytes()
}

/// Append the transcript's second line, as the agent's tool writes it.
fn second_turn(session: &Session) -> &'static [u8] {
    let line = b"{\"turn\":2}\n";
    let mut transcript = fs::OpenOptions::new()
        .append(true)
        .open(&session.transcript)
        .unwrap();
    transcript.write_all(line).unwrap();
    line
}

/// `machine`'s daemon as an app reaches it, as the user.
pub(super) fn app(machine: &Base) -> Connector {
    let state = machine.root.path().join("state");
    Connector {
        paths: shoal_protocol::paths::Paths {
            home: machine.root.path().into(),
            config_home: machine.root.path().join(".config"),
            socket: state.join("daemon.sock"),
            state,
        },
        scope: None,
    }
}

/// Add the transcript's bytes `follow` brings to `transcript`, until it
/// ends with `expected`.
async fn bytes_until<D: Daemon>(
    follow: &mut SessionFollow<D>,
    transcript: &mut Vec<u8>,
    expected: &[u8],
) {
    while !transcript.ends_with(expected) {
        match follow.next().await.unwrap() {
            Followed::Bytes {
                file,
                offset,
                bytes,
                ..
            } if file.ends_with("followed.jsonl") => {
                assert_eq!(offset, transcript.len() as u64);
                transcript.extend(bytes);
            }
            followed => panic!("expected the transcript's bytes, got {followed:?}"),
        }
    }
}

/// The session's ID as a request selects its space.
fn selected(session: &Session) -> SpaceSelector {
    SpaceSelector::id(&session.space.as_str().into())
}

/// Read the session `follow` brings first, which must be the one the agent
/// reported.
async fn followed_session<D: Daemon>(follow: &mut SessionFollow<D>) {
    let Followed::Session(followed) = follow.next().await.unwrap() else {
        panic!("expected the session first");
    };
    assert_eq!(followed.session.session.as_str(), "followed");
}

#[test]
fn a_machine_follows_a_session_on_a_third_machine_as_its_tool_writes_it() {
    let hub = machine(true, "app");
    let session = laptop_session(&hub);
    let desk = machine(false, "app");
    join(&desk, &hub, "desk");
    listed(&desk, &session.space, &session.laptop_id);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let mut follow =
            follow_session(app(&desk), selected(&session), None, FollowStart::default())
                .await
                .unwrap();
        followed_session(&mut follow).await;
        let mut followed = Vec::new();
        bytes_until(&mut follow, &mut followed, &first_turn()).await;
        let second = second_turn(&session);
        bytes_until(&mut follow, &mut followed, second).await;
        assert_eq!(followed, [first_turn(), second.to_vec()].concat());
    });
}

#[test]
fn a_machine_follows_a_session_on_a_third_machine_from_its_end_and_reads_what_came_before() {
    let hub = machine(true, "app");
    let session = laptop_session(&hub);
    let second = second_turn(&session);
    let desk = machine(false, "app");
    join(&desk, &hub, "desk");
    listed(&desk, &session.space, &session.laptop_id);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        // The last line and the newline before it, which starts no line.
        let start = FollowStart {
            tail: Some(second.len() as u64 + 1),
            ..FollowStart::default()
        };
        let mut follow = follow_session(app(&desk), selected(&session), None, start)
            .await
            .unwrap();
        followed_session(&mut follow).await;
        let next = follow.next().await.unwrap();
        let Followed::Bytes {
            file,
            offset,
            bytes,
            ..
        } = next
        else {
            panic!("expected the transcript's end, got {next:?}");
        };
        assert_eq!(
            (offset, bytes.as_slice()),
            (first_turn().len() as u64, second)
        );
        let (desk, space) = (app(&desk), selected(&session));
        let earlier = read_session_file(&desk, space, "followed".into(), file, 0..10)
            .await
            .unwrap();
        assert_eq!(
            (earlier.offset, earlier.bytes.as_slice()),
            (0, &first_turn()[..10])
        );
    });
}

/// A follow of [`Session`] that read the transcript's first line, which a
/// test then restarts a daemon below.
struct Reading {
    runtime: tokio::runtime::Runtime,
    follow: SessionFollow<Connector>,
}

/// Follow `session` from `follower` until it read the transcript so far.
fn reading(session: &Session, follower: Connector) -> Reading {
    reading_space(selected(session), follower)
}

/// Follow the space `space` from `follower` until it read the transcript
/// so far.
fn reading_space(space: SpaceSelector, follower: Connector) -> Reading {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let follow = runtime.block_on(async {
        let mut follow = follow_session(follower, space, None, FollowStart::default())
            .await
            .unwrap();
        followed_session(&mut follow).await;
        bytes_until(&mut follow, &mut Vec::new(), &first_turn()).await;
        follow
    });
    Reading { runtime, follow }
}

impl Reading {
    /// Check that the follow goes on with only what `session`'s transcript
    /// gains from now on.
    fn goes_on(mut self, session: &Session) {
        let second = second_turn(session);
        let next = self.runtime.block_on(self.follow.next()).unwrap();
        let Followed::Bytes { offset, bytes, .. } = next else {
            panic!("expected only what the transcript gained, got {next:?}");
        };
        assert_eq!(
            (offset, bytes.as_slice()),
            (first_turn().len() as u64, second)
        );
    }
}

#[test]
fn a_follow_goes_on_from_where_it_read_after_a_daemon_restart() {
    let hub = machine(true, "app");
    let mut session = laptop_session(&hub);
    let reading = reading(&session, app(&session.laptop));
    session.laptop.restart();
    reading.goes_on(&session);
}

/// The hub and a laptop with [`Session`], and a desk that follows it
/// through the hub until it read the transcript so far.
fn followed_from_the_desk() -> (Base, Session, Base, Reading) {
    let hub = machine(true, "app");
    let session = laptop_session(&hub);
    let desk = machine(false, "app");
    join(&desk, &hub, "desk");
    listed(&desk, &session.space, &session.laptop_id);
    let reading = reading(&session, app(&desk));
    (hub, session, desk, reading)
}

#[test]
fn a_follow_by_number_goes_on_in_its_space_after_joining_renumbered_it() {
    let hub = machine(true, "app");
    workspace(&hub, "takes-the-number");
    let mut laptop = start_laptop();
    let (space, transcript) = session_on(&laptop);
    let number = |laptop: &Base| {
        let spaces = laptop.ok(&["list"]);
        let listed = (spaces.as_array().unwrap().iter()).find(|listed| listed["id"] == space);
        listed.unwrap()["number"].as_u64().unwrap().to_string()
    };
    let first = number(&laptop);
    let by_number = SpaceSelector::parse(&first).unwrap();
    let reading = reading_space(by_number, app(&laptop));
    let laptop_id = join(&laptop, &hub, "laptop");
    wait_for("the renumbered space", || {
        (number(&laptop) != first).then_some(())
    });
    // Followed again, the number names the hub's space now.
    laptop.restart();
    let session = Session {
        laptop,
        laptop_id,
        space,
        transcript,
    };
    reading.goes_on(&session);
}

#[test]
fn a_follow_through_the_hub_goes_on_once_the_restarted_machine_rejoins() {
    let (_hub, mut session, _desk, reading) = followed_from_the_desk();
    session.laptop.restart();
    reading.goes_on(&session);
}

#[test]
fn a_follow_through_the_hub_goes_on_once_the_hub_is_back() {
    let (mut hub, session, _desk, reading) = followed_from_the_desk();
    hub.restart();
    reading.goes_on(&session);
}

/// A token of the laptop's space, as its process holds one.
fn issued_token(session: &Session) -> String {
    let issued = session
        .laptop
        .request(serde_json::json!({"issue_scope": {"space": session.space}}));
    issued["data"].as_str().unwrap().to_owned()
}

/// Revoke `token`, which `session`'s space issued.
fn revoke(session: &Session, token: &str) {
    let revoke = serde_json::json!({"revoke_scope": {"space": session.space, "token": token}});
    let revoked = session.laptop.request(revoke);
    assert_ne!(revoked["type"], "error", "{revoked}");
}

#[test]
fn a_follow_ends_once_its_scope_token_is_revoked() {
    let hub = machine(true, "app");
    let session = laptop_session(&hub);
    let token = issued_token(&session);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let scoped = app(&session.laptop).scope(token.as_str().into());
    let mut follow = runtime.block_on(async {
        let mut follow = follow_session(scoped, selected(&session), None, FollowStart::default())
            .await
            .unwrap();
        followed_session(&mut follow).await;
        bytes_until(&mut follow, &mut Vec::new(), &first_turn()).await;
        follow
    });
    revoke(&session, &token);
    let error = runtime.block_on(follow.next()).unwrap_err().to_string();
    assert!(error.contains("scope"), "{error}");
}

#[test]
fn a_paused_follow_reads_nothing_more_once_its_token_is_revoked() {
    let hub = machine(true, "app");
    let session = laptop_session(&hub);
    // More than the connection holds while its client reads nothing.
    let long = "y".repeat(8 << 20);
    let mut transcript = fs::OpenOptions::new()
        .append(true)
        .open(&session.transcript)
        .unwrap();
    transcript.write_all(long.as_bytes()).unwrap();
    let whole = first_turn().len() + long.len();
    let token = issued_token(&session);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let scoped = app(&session.laptop).scope(token.as_str().into());
    let mut follow = runtime
        .block_on(follow_session(
            scoped,
            selected(&session),
            None,
            FollowStart::default(),
        ))
        .unwrap();
    runtime.block_on(followed_session(&mut follow));
    revoke(&session, &token);
    let mut read = 0;
    let error = loop {
        match runtime.block_on(follow.next()) {
            Ok(Followed::Bytes { bytes, .. }) => read += bytes.len(),
            Ok(followed) => panic!("expected the transcript's bytes, got {followed:?}"),
            Err(error) => break error.to_string(),
        }
    };
    assert!(error.contains("scope"), "{error}");
    assert!(
        read < whole,
        "read the whole transcript after the revocation"
    );
}

#[test]
fn following_a_session_on_an_offline_machine_fails_at_once_naming_it() {
    let hub = machine(true, "app");
    let session = laptop_session(&hub);
    reroute(&session.laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let refused = runtime.block_on(follow_session(
        app(&hub),
        selected(&session),
        None,
        FollowStart::default(),
    ));
    let error = format!("{:#}", refused.err().expect("a refusal"));
    assert!(error.contains("machine laptop is offline"), "{error}");
}
