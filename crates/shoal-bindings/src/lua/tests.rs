use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    rc::Rc,
};

use mlua::{Function, Lua, LuaSerdeExt, Table, Value as LuaValue};
use serde_json::{Value, json};
use shoal_daemon::test_daemon::TestDaemon;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::{
    document::Document,
    test_support::{document, installed_python, manifest_dir, post_params, serve_sessions},
};

fn rendered() -> BTreeMap<String, String> {
    let document = Document::parse(&document(post_params(), json!({}))).unwrap();
    files(&Model::build(&document).unwrap()).unwrap()
}

#[test]
fn an_enum_takes_the_namespace_of_the_first_subject_that_reaches_it() {
    let files = rendered();

    let constants = &files[&format!("{DIRECTORY}/constants.lua")];
    let expected = "    subscriptions = {\n        record_kind = {\n            SPACE = \"space\",\n            \
        THREAD = \"thread\",\n        },\n        update_kind = {\n            CHANGED = \"changed\",\n";
    assert!(constants.contains(expected), "{constants}");
    assert!(
        constants.contains("    events = {\n        ENDED = \"ended\",\n        SPACE_CHANGED = \"space.changed\",\n"),
        "{constants}"
    );
}

#[test]
fn an_enum_named_after_a_subject_that_does_not_reach_it_takes_one_that_does() {
    let mut params = post_params();
    let verdict = json!({"$ref": "#/components/schemas/SubscriptionVerdict"});
    params
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "verdict", "schema": verdict}));
    let schemas = json!({"SubscriptionVerdict": {"type": "string", "enum": ["approve"]}});
    let document = Document::parse(&document(params, schemas)).unwrap();

    let files = files(&Model::build(&document).unwrap()).unwrap();

    let constants = &files[&format!("{DIRECTORY}/constants.lua")];
    let expected =
        "    threads = {\n        subscription_verdict = {\n            APPROVE = \"approve\",\n";
    assert!(constants.contains(expected), "{constants}");
}

#[test]
fn a_subject_that_takes_a_root_key_is_refused() {
    let mut document: Value = serde_json::from_str(&document(post_params(), json!({}))).unwrap();
    document["methods"][0]["name"] = "shoal/events/post".into();
    let model = Model::build(&Document::parse(&document.to_string()).unwrap()).unwrap();

    let error = files(&model).unwrap_err();

    assert_eq!(
        error,
        Error::new(
            "subject events",
            "its constants take a key the bindings' root holds"
        )
    );
}

#[test]
fn a_method_takes_its_target_its_options_and_a_callback() {
    let files = rendered();

    let methods = &files[&format!("{DIRECTORY}/methods.lua")];
    let expected = "    api.threads.post = function(thread, opts, callback)\n        opts = opts or {}\n        \
        local params = {\n            thread = thread,\n            text = opts.text,\n        }\n        \
        return request(\"shoal/threads/post\", params, decode, callback)\n    end\n";
    assert!(methods.contains(expected), "{methods}");
}

/// A client of one session, which reads the response to each request
/// before it sends the next and keeps the notifications that come first.
struct Session {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    last: i64,
    notifications: VecDeque<Value>,
    /// The params of the latest request.
    sent: Value,
}

impl Session {
    fn connect(socket: &Path) -> Self {
        let stream = UnixStream::connect(socket).unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        Self {
            stream,
            reader,
            last: 0,
            notifications: VecDeque::new(),
            sent: Value::Null,
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.last += 1;
        self.sent = params.clone();
        let message =
            json!({"jsonrpc": "2.0", "id": self.last, "method": method, "params": params});
        let body = message.to_string();
        write!(self.stream, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        loop {
            let mut message = self.read();
            if message.get("id") == Some(&json!(self.last)) {
                return match message.get_mut("error") {
                    Some(error) => Err(error.take()),
                    None => Ok(message["result"].take()),
                };
            }
            self.notifications.push_back(message);
        }
    }

    fn notification(&mut self) -> Value {
        self.notifications
            .pop_front()
            .unwrap_or_else(|| self.read())
    }

    fn read(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(
                self.reader.read_line(&mut line).unwrap() > 0,
                "the session ended"
            );
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        self.reader.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }
}

/// Lua 5.1 holds every number as a double: send a whole one as an integer.
fn whole_numbers(value: Value) -> Value {
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(float) if float.fract() == 0.0 && float.abs() < 2f64.powi(53) => {
                json!(float as i64)
            }
            _ => Value::Number(number),
        },
        Value::Array(items) => Value::Array(items.into_iter().map(whole_numbers).collect()),
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, value)| (key, whole_numbers(value)))
                .collect(),
        ),
        other => other,
    }
}

/// A Lua state that requires the library shoal-core installs below `state`.
fn runtime_state(state: &Path) -> Lua {
    let runtime = shoal_core::lua::install(state).unwrap();
    let lua = Lua::new();
    let package: Table = lua.globals().get("package").unwrap();
    package
        .set("path", shoal_core::lua::package_path(&runtime))
        .unwrap();
    lua
}

/// The bindings bound to a test runtime over `session`, the function that
/// delivers its next notification, and the one that gives the params of
/// the latest request as the session received them.
fn bind(lua: &Lua, session: Session) -> (Table, Function, Function) {
    let session = Rc::new(RefCell::new(session));
    let handlers: Rc<RefCell<HashMap<String, Function>>> = Rc::default();
    let requests = (session.clone(), handlers.clone());
    let request = lua
        .create_function(
            move |lua,
                  (method, params, decode, callback, notification): (
                String,
                LuaValue,
                Function,
                Option<Function>,
                Option<Table>,
            )| {
                let params = whole_numbers(lua.from_value(params)?);
                let response = requests.0.borrow_mut().request(&method, params);
                if let Some(notification) = notification {
                    let name: String = notification.get("method")?;
                    requests
                        .1
                        .borrow_mut()
                        .insert(name, notification.get("handler")?);
                }
                let (err, result) = match response {
                    Ok(result) => (LuaValue::Nil, lua.to_value(&result)?),
                    Err(error) => (lua.to_value(&error)?, LuaValue::Nil),
                };
                let (err, result): (LuaValue, LuaValue) = decode.call((err, result))?;
                match callback {
                    Some(callback) => callback
                        .call::<()>((err, result))
                        .map(|()| (LuaValue::Nil, LuaValue::Nil)),
                    None => Ok((result, err)),
                }
            },
        )
        .unwrap();
    let runtime = lua.create_table().unwrap();
    runtime.set("request", request).unwrap();
    let bindings: Function = lua
        .load("return require('shoal.generated.methods')")
        .eval()
        .unwrap();
    let api: Table = bindings.call(runtime).unwrap();
    let requests = session.clone();
    let sent = lua
        .create_function(move |lua, ()| lua.to_value(&requests.borrow().sent))
        .unwrap();
    let pump = lua
        .create_function(move |lua, ()| {
            let message = session.borrow_mut().notification();
            let method = message["method"].as_str().unwrap_or_default().to_owned();
            let handler = handlers.borrow().get(&method).cloned();
            let handler =
                handler.ok_or_else(|| mlua::Error::external(format!("no handler of {method}")))?;
            handler.call::<()>(lua.to_value(&message["params"])?)
        })
        .unwrap();
    (api, pump, sent)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bindings_call_an_isolated_session() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("first").await;
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let socket = root.path().join("rpc.sock");
    serve_sessions(&daemon, &socket);
    let space = SpaceSelector::Number(workspace.number).to_string();

    let failures = tokio::task::spawn_blocking(move || {
        let lua = runtime_state(root.path());
        let script = manifest_dir().join("src/lua/tests/session.lua");
        let tests: Table = lua
            .load(std::fs::read_to_string(script).unwrap())
            .eval()
            .unwrap();
        let constants: Table = lua
            .load("return require('shoal.generated.constants')")
            .eval()
            .unwrap();
        let mut names: Vec<String> = tests
            .pairs::<String, Function>()
            .map(|pair| pair.unwrap().0)
            .collect();
        names.sort();
        let mut failures = Vec::new();
        for name in names {
            let test: Function = tests.get(name.as_str()).unwrap();
            let (api, pump, sent) = bind(&lua, Session::connect(&socket));
            let arguments = (api, constants.clone(), pump, space.clone(), sent);
            if let Err(error) = test.call::<()>(arguments) {
                failures.push(format!("{name}: {error}"));
            }
        }
        failures
    })
    .await
    .unwrap();

    assert!(failures.is_empty(), "{failures:#?}");
}

const POST: &str = "{\"method\":\"shoal/threads/post\",\"params\":{\"text\":\"Looks good!\",\"thread\":\"s12/t3\"}}";

#[test]
fn lua_sends_the_example_post_as_python_does() {
    let state = tempfile::tempdir().unwrap();
    let lua = runtime_state(state.path());
    let sent: Table = lua
        .load(
            "local sent = {}\n\
             local api = require('shoal.generated.methods')({ request = function(method, params)\n\
                 sent.method, sent.params = method, params\n\
             end })\n\
             api.threads.post('s12/t3', { text = 'Looks good!' })\n\
             return sent",
        )
        .eval()
        .unwrap();
    let python = std::process::Command::new("python3")
        .args(["-B", "-I", "-c"])
        .arg(
            "import json, sys\n\
             sys.path.insert(0, sys.argv[1])\n\
             from shoal import rpc\n\
             sent = {}\n\
             def capture(method, params, write):\n\
             \x20   sent.update(method=method, params=params)\n\
             \x20   raise rpc.ResponseError(0, 'captured')\n\
             rpc.install(capture)\n\
             try:\n\
             \x20   rpc.threads.post('s12/t3', text='Looks good!')\n\
             except rpc.RpcError:\n\
             \x20   pass\n\
             print(json.dumps(sent, sort_keys=True, separators=(',', ':')))",
        )
        .arg(installed_python(state.path()))
        .output()
        .unwrap();

    let lua: Value = lua.from_value(LuaValue::Table(sent)).unwrap();
    assert_eq!(lua.to_string(), POST);
    let printed = String::from_utf8_lossy(&python.stdout);
    assert_eq!(
        printed.trim(),
        POST,
        "{}",
        String::from_utf8_lossy(&python.stderr)
    );
}

mod library;
