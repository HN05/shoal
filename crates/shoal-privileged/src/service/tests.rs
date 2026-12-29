use std::{io::Write as _, sync::mpsc};

use serde_json::{Value, json};
use shoal_core::test_support::stalls::{receive, together};
use shoal_privileged_protocol::{Client, Perform, Status, Unavailable, Unperformed};

use super::*;
use crate::{
    installed,
    stand_in::{Fault, Files, Request, Site, make, remove, run, served},
    trusted_files::Owner,
};

/// How long a service process stays idle. A test that pauses for longer meets
/// the next process.
const BRIEF: Duration = Duration::from_millis(50);
const UNTIL_THE_NEXT: Duration = Duration::from_secs(60);

/// systemd's part: it holds the socket and starts a service process, here a
/// call of a thread, whenever a caller waits there.
struct Activated {
    site: Site,
    listener: UnixListener,
}

impl Activated {
    fn new(site: Site) -> Self {
        let listener = UnixListener::bind(site.socket()).unwrap();
        Self { site, listener }
    }

    fn client(&self) -> Client {
        Client::at(&self.site.socket())
    }

    /// Start a process for each caller that finds none, however late it comes.
    /// The receiver tells the end of each.
    fn activate(&self) -> mpsc::Receiver<()> {
        let (policy, state) = (self.site.policy(), self.site.state());
        let listener = self.listener.try_clone().unwrap();
        let (ended, ends) = mpsc::channel();
        thread::spawn(move || {
            loop {
                while !readable(&listener, UNTIL_THE_NEXT).unwrap() {}
                let owner = Owner::this_user();
                let runs = Runs::open(Files::default(), &policy, &state, owner).unwrap();
                Service::new(runs).serve(&listener, BRIEF).unwrap();
                if ended.send(()).is_err() {
                    return;
                }
            }
        });
        ends
    }

    /// The reply to `message`, framed as it is, or `None` once the service
    /// hangs up. The service frees a caller's place only after its reply, so
    /// one that asks again and again can find its own earlier requests there.
    fn send(&self, message: &[u8]) -> Option<Value> {
        loop {
            let reply = self.send_once(message)?;
            if reply["answer"] != json!({"refused": "busy"}) {
                return Some(reply);
            }
            thread::yield_now();
        }
    }

    fn send_once(&self, message: &[u8]) -> Option<Value> {
        let mut stream = UnixStream::connect(self.site.socket()).unwrap();
        // A denied caller's reply can precede its request, and then the write
        // fails.
        let _ = write_frame(&mut stream, message);
        let reply = read_frame(&mut stream).ok()?;
        Some(serde_json::from_slice(&reply).unwrap())
    }

    fn answer(&self, request: &Value) -> Value {
        let reply = self.send(request.to_string().as_bytes()).unwrap();
        assert_eq!(reply["version"], VERSION);
        reply["answer"].clone()
    }
}

fn perform(client: &Client, id: &str) -> Result<(), Unperformed> {
    client.perform(run(id), make(id).operation)
}

#[test]
fn a_waiting_caller_is_served_by_each_activation() {
    let activated = Activated::new(Site::serving(&[served()]));
    let client = activated.client();
    let ends = activated.activate();

    for id in ["a", "b"] {
        assert_eq!(perform(&client, id), Ok(()));
        receive("the idle service's end", &ends);
    }

    assert_eq!(activated.site.made(served()), ["a", "b"]);
}

#[test]
fn a_service_with_an_obligation_outlives_its_callers() {
    let activated = Activated::new(Site::serving(&[served()]));
    let client = activated.client();
    let ends = activated.activate();
    let guard = Request::Make { guarded: true };
    client.perform(run("guard"), guard).unwrap();

    thread::sleep(BRIEF * 4);
    assert!(ends.try_recv().is_err(), "the service ended");

    let release = remove("release", "guard").operation;
    client.perform(run("release"), release).unwrap();
    receive("the released service's end", &ends);
}

#[test]
fn one_users_slow_recovery_holds_up_no_other_user() {
    let other = served() + 1;
    let site = Site::serving(&[served(), other]);
    let failing = site.runs_with(Files::failing(Fault::BeforeEffect));
    failing.perform(other, make("a")).unwrap_err();
    let files = Files::default();
    let gate = files.gate.clone();
    let slow = gate.lock().unwrap();
    let service = Service::new(site.runs_with(files));
    let activated = Activated::new(site);
    let listener = activated.listener.try_clone().unwrap();
    let (ended, end) = mpsc::channel();
    thread::spawn(move || ended.send(service.serve(&listener, BRIEF)));

    activated.client().status().unwrap();
    assert!(activated.site.made(other).is_empty());

    drop(slow);
    receive("the end once the run recovered", &end).unwrap();
    assert_eq!(activated.site.made(other), ["a"]);
}

#[test]
fn the_status_names_the_callers_operations() {
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();

    let Status { operations } = activated.client().status().unwrap();

    assert_eq!(operations.len(), 1);
    assert_eq!(operations[0].name, "files");
}

#[test]
fn a_user_the_policy_does_not_name_is_denied_whatever_they_say() {
    let activated = Activated::new(Site::serving(&[served() + 1]));
    let _ends = activated.activate();
    let client = activated.client();

    assert_eq!(client.status(), Err(Unavailable::Denied));
    assert_eq!(
        perform(&client, "a"),
        Err(Unperformed::Unavailable(Unavailable::Denied))
    );
    let claim = json!({"version": VERSION, "uid": served() + 1, "ask": "status"});
    assert_eq!(activated.answer(&claim), json!({"refused": "denied"}));
}

#[test]
fn an_unusable_policy_is_reported() {
    let site = Site::serving(&[served()]);
    site.write_policy_text("broken");
    let activated = Activated::new(site);
    let _ends = activated.activate();

    let status = activated.client().status();

    assert_eq!(status, Err(Unavailable::Misconfigured));
}

#[test]
fn another_version_gets_the_status_and_nothing_else() {
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();

    let status = activated.answer(&json!({"version": "0.0.1", "ask": "status", "new": 1}));
    assert!(status["status"]["operations"].is_array(), "{status}");

    let runs = [
        json!({"perform": {"id": "a", "operation": {"make": {"guarded": false}}}}),
        json!({"from_the_future": {}}),
    ];
    for ask in runs {
        let answer = activated.answer(&json!({"version": "0.0.1", "ask": ask}));
        assert_eq!(answer, json!({"refused": "incompatible"}));
    }
    assert!(activated.site.made(served()).is_empty());
}

#[test]
fn what_is_no_operation_is_malformed() {
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();
    let make = json!({"make": {"guarded": false}});

    for ask in [
        json!("shutdown"),
        json!({"perform": {"id": "a", "operation": {"exec": ["sh"]}}}),
        json!({"perform": {"id": "a", "operation": {"make": {"guarded": false, "file": "/x"}}}}),
        json!({"perform": {"id": "a", "operation": {"remove": {"record": "../../etc"}}}}),
        json!({"perform": {"id": "../a", "operation": make}}),
        json!({"perform": {"id": "a", "operation": make, "uid": 0}}),
        json!({"perform": {"id": "a", "operation": make}, "status": null}),
        json!(null),
    ] {
        let answer = activated.answer(&json!({"version": VERSION, "ask": ask}));
        assert!(
            answer["refused"]["malformed"].is_string(),
            "{ask}: {answer}"
        );
    }
    for message in [&b"\xff\xfe"[..], b"{", b"[]", b"{\"ask\":\"status\"}"] {
        let answer = activated.send(message).unwrap()["answer"].clone();
        assert!(answer["refused"]["malformed"].is_string(), "{answer}");
    }
    assert!(activated.site.made(served()).is_empty());
}

#[test]
fn an_oversized_or_unfinished_message_gets_no_answer() {
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();

    for bytes in [&u32::MAX.to_be_bytes()[..], &[0, 0, 0, 9, b'{']] {
        let mut stream = UnixStream::connect(activated.site.socket()).unwrap();
        stream.write_all(bytes).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(read_frame(&mut stream).is_err());
    }
    activated.client().status().unwrap();
}

#[test]
fn a_user_with_too_many_silent_connections_is_busy_until_they_close() {
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();
    let connect = || UnixStream::connect(activated.site.socket()).unwrap();
    let mut silent: Vec<_> = std::iter::repeat_with(connect).take(64).collect();

    // The service took the connections in order, so the last was refused.
    let refused = read_frame(silent.last_mut().unwrap()).unwrap();
    let refused: Value = serde_json::from_slice(&refused).unwrap();
    assert_eq!(refused["answer"], json!({"refused": "busy"}));

    drop(silent);
    let client = activated.client();
    let mut status = client.status();
    while status == Err(Unavailable::Busy) {
        thread::yield_now();
        status = client.status();
    }
    status.unwrap();
}

#[test]
fn callers_at_once_are_each_answered() {
    const CALLERS: usize = 6;
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();
    let client = activated.client();
    let arrive = together(CALLERS);

    thread::scope(|scope| {
        for caller in 0..CALLERS {
            let (client, arrive) = (&client, &arrive);
            scope.spawn(move || {
                arrive();
                perform(client, ["a", "b", "c"][caller % 3]).unwrap();
            });
        }
    });

    assert_eq!(activated.site.made(served()), ["a", "b", "c"]);
}

#[test]
fn a_caller_that_leaves_before_the_answer_finds_it_later() {
    let activated = Activated::new(Site::serving(&[served()]));
    let _ends = activated.activate();
    let ask = json!({"perform": {"id": "a", "operation": {"make": {"guarded": false}}}});
    let request = json!({"version": VERSION, "ask": ask}).to_string();
    let mut stream = UnixStream::connect(activated.site.socket()).unwrap();
    write_frame(&mut stream, request.as_bytes()).unwrap();
    drop(stream);

    perform(&activated.client(), "a").unwrap();

    assert_eq!(activated.site.made(served()), ["a"]);
}

#[test]
fn the_installed_service_offers_no_operation() {
    let run = Ask::Perform(Perform {
        id: run("a"),
        operation: "exec",
    });
    let request = Asked {
        version: VERSION.to_owned(),
        ask: run,
    };
    let request = serde_json::to_vec(&request).unwrap();

    let understood = understood::<installed::Request>(&request);

    assert!(
        matches!(understood, Err(Refusal::Malformed(_))),
        "{understood:?}"
    );
}
