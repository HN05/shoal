//! `require("shoal")` over its stream transport, with an adapter that
//! connects to an isolated session's socket and a JSON codec from serde.
use std::{cell::RefCell, io::Read, net::Shutdown, path::PathBuf, rc::Rc, time::Duration};

use mlua::{
    Function, Lua, LuaSerdeExt, LuaString, Table, Value as LuaValue, serde::SerializeOptions,
};
use serde_json::Value;

use super::{TestDaemon, UnixStream, manifest_dir, runtime_state, serve_sessions, whole_numbers};
use shoal_protocol::space_names::SpaceSelector;

/// The connection the adapter holds, and the callbacks of the transport.
#[derive(Default)]
struct Connection {
    stream: Option<UnixStream>,
    on_data: Option<Function>,
    on_closed: Option<Function>,
}

/// A stream adapter for `socket`; the functions that read the next bytes
/// the session sent and that end the connection as a process exit does.
fn adapter(lua: &Lua, socket: PathBuf) -> (Table, Function, Function) {
    let connection: Rc<RefCell<Connection>> = Rc::default();
    let adapter = lua.create_table().unwrap();
    let held = connection.clone();
    let connect = lua
        .create_function(move |lua, (on_data, on_closed): (Function, Function)| {
            let stream = UnixStream::connect(&socket).map_err(mlua::Error::external)?;
            stream
                .set_read_timeout(Some(Duration::from_secs(60)))
                .map_err(mlua::Error::external)?;
            let writer = stream.try_clone().map_err(mlua::Error::external)?;
            *held.borrow_mut() = Connection {
                stream: Some(stream),
                on_data: Some(on_data),
                on_closed: Some(on_closed),
            };
            let link = lua.create_table()?;
            let written = RefCell::new(writer);
            link.set(
                "write",
                lua.create_function(move |_, bytes: LuaString| {
                    use std::io::Write;
                    written
                        .borrow_mut()
                        .write_all(&bytes.as_bytes())
                        .map_err(mlua::Error::external)
                })?,
            )?;
            let closing = held.clone();
            link.set(
                "close",
                lua.create_function(move |_, ()| {
                    if let Some(stream) = closing.borrow_mut().stream.take() {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                    Ok(())
                })?,
            )?;
            Ok(link)
        })
        .unwrap();
    adapter.set("connect", connect).unwrap();
    adapter
        .set(
            "encode",
            lua.create_function(|lua, value: LuaValue| {
                let value: Value = lua.from_value(value)?;
                Ok(whole_numbers(value).to_string())
            })
            .unwrap(),
        )
        .unwrap();
    adapter
        .set(
            "decode",
            lua.create_function(|lua, text: String| {
                let value: Value = serde_json::from_str(&text).map_err(mlua::Error::external)?;
                let options = SerializeOptions::new()
                    .serialize_none_to_null(false)
                    .serialize_unit_to_null(false);
                lua.to_value_with(&value, options)
            })
            .unwrap(),
        )
        .unwrap();
    let reading = connection.clone();
    let pump = lua
        .create_function(move |lua, ()| {
            let mut stream = (reading.borrow().stream.as_ref())
                .map(UnixStream::try_clone)
                .transpose()
                .map_err(mlua::Error::external)?
                .ok_or_else(|| mlua::Error::external("no session is connected"))?;
            let mut bytes = vec![0; 65536];
            let read = stream.read(&mut bytes).map_err(mlua::Error::external)?;
            let (on_data, on_closed) = {
                let connection = reading.borrow();
                (connection.on_data.clone(), connection.on_closed.clone())
            };
            if read == 0 {
                reading.borrow_mut().stream = None;
                return on_closed.map_or(Ok(()), |closed| closed.call("the session ended"));
            }
            let chunk = lua.create_string(&bytes[..read])?;
            on_data.map_or(Ok(()), |data| data.call(chunk))
        })
        .unwrap();
    let severing = connection;
    let sever = lua
        .create_function(move |_, ()| {
            let (stream, on_closed) = {
                let mut connection = severing.borrow_mut();
                (connection.stream.take(), connection.on_closed.clone())
            };
            if let Some(stream) = stream {
                let _ = stream.shutdown(Shutdown::Both);
            }
            on_closed.map_or(Ok(()), |closed| closed.call("the process exited"))
        })
        .unwrap();
    (adapter, pump, sever)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_library_calls_an_isolated_session_through_its_stream_transport() {
    let daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("first").await;
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let socket = root.path().join("rpc.sock");
    serve_sessions(&daemon, &socket);
    let space = SpaceSelector::Number(workspace.number).to_string();

    let failures = tokio::task::spawn_blocking(move || {
        let script = manifest_dir().join("src/lua/tests/library.lua");
        let script = std::fs::read_to_string(script).unwrap();
        let probe = runtime_state(root.path());
        let tests: Table = probe.load(script.as_str()).eval().unwrap();
        let mut names: Vec<String> = tests
            .pairs::<String, Function>()
            .map(|pair| pair.unwrap().0)
            .collect();
        names.sort();
        let mut failures = Vec::new();
        for name in names {
            let lua = runtime_state(root.path());
            let (adapter, pump, sever) = adapter(&lua, socket.clone());
            let setup: Function = lua
                .load(
                    "return function(adapter)\n\
                     local shoal = require('shoal')\n\
                     shoal.setup({ transport = require('shoal.stream').new(adapter) })\n\
                     return shoal\n\
                     end",
                )
                .eval()
                .unwrap();
            let shoal: Table = setup.call(adapter).unwrap();
            let tests: Table = lua.load(script.as_str()).eval().unwrap();
            let test: Function = tests.get(name.as_str()).unwrap();
            if let Err(error) = test.call::<()>((shoal, pump, sever, space.clone())) {
                failures.push(format!("{name}: {error}"));
            }
        }
        failures
    })
    .await
    .unwrap();

    assert!(failures.is_empty(), "{failures:#?}");
}
