-- Calls of the Lua bindings against an isolated `shoal rpc` session. Each
-- test takes the bound bindings, their constants, a function that delivers
-- the next notification, a workspace's selector and a function that gives
-- the params the session received last; each runs on a session of its own.
local ABOVE_DOUBLES = "9007199254740993"

local tests = {}

local function initialized(api, constants)
    local result, err = api.initialize({ protocol = constants.PROTOCOL, client = "tests" })
    assert(err == nil, err and err.message)
    return result
end

function tests.initialize_with_the_generated_protocol(api, constants)
    local result = initialized(api, constants)
    assert(result.protocol == constants.PROTOCOL, result.protocol)
end

function tests.initialize_with_another_protocol_fails(api, constants)
    local result, err = api.initialize({ protocol = "0.0", client = "tests" })
    assert(result == nil, "initialize accepted another protocol")
    assert(err.code == constants.errors.PROTOCOL_MISMATCH, err.code)
    assert(err.details.kind == "protocol_mismatch" and err.details.client == "0.0", err.details.kind)
end

function tests.a_structured_error_reaches_the_callback(api, constants)
    initialized(api, constants)
    local called = false
    api.threads.show("s999999/t1", nil, function(err, result)
        called = true
        assert(result == nil, "the thread exists")
        assert(err.code == constants.errors.NOT_FOUND, err.code)
        assert(err.rpc_code == 1, err.rpc_code)
    end)
    assert(called, "the callback never ran")
end

function tests.enum_inputs_absent_fields_and_wide_integers(api, constants, _, space)
    initialized(api, constants)
    local kinds = constants.threads.kind
    local opened = assert(api.threads.open({ name = "Handle empty input", body = "Return early.", kind = kinds.REQUEST, to = space }))
    assert(opened.kind == kinds.REQUEST, opened.kind)
    assert(opened.resolution == nil, "an open thread has a resolution")
    assert(type(opened.id) == "string" and opened.id:match("^%d+$"), tostring(opened.id))
    assert(opened.posts[1].text == "Return early.", opened.posts[1].text)
    local listed = assert(api.threads.list({ space = space, state = constants.threads.state.OPEN }))
    local found = false
    for _, thread in ipairs(listed.threads) do
        found = found or thread.id == opened.id
    end
    assert(found, "the open threads lack the new one")
end

function tests.empty_arrays_and_tagged_variants(api, constants, _, space)
    initialized(api, constants)
    local listed = assert(api.threads.list({ space = space, state = constants.threads.state.RESOLVED }))
    assert(#listed.threads == 0, #listed.threads)
    local entity = assert(api.spaces.resolve(space)).entity
    assert(entity.kind == constants.spaces.entity_kind.SPACE, entity.kind)
end

function tests.integers_above_doubles_travel_as_exact_strings(api, constants, _, space, sent)
    initialized(api, constants)
    local thread = { space_number = tonumber(space:sub(2)), item = 1, number = space .. "/t1" }
    local result, err = api.agents.interrupt(space, { expected = { thread = thread, turn = ABOVE_DOUBLES } })
    assert(result == nil, "interrupted a turn no agent runs")
    assert(err.code == constants.errors.NOT_FOUND, err.code .. ": " .. err.message)
    assert(sent().expected.turn == ABOVE_DOUBLES, sent().expected.turn)
end

function tests.a_subscription_delivers_a_snapshot(api, constants, pump)
    initialized(api, constants)
    local updates = {}
    local subscribed = assert(api.subscriptions.subscribe({ topics = { constants.subscriptions.topic.THREADS } }, function(params)
        updates[#updates + 1] = params
    end))
    pump()
    assert(updates[1].subscription == subscribed.subscription, updates[1].subscription)
    assert(updates[1].update.kind == "snapshot", updates[1].update.kind)
end

return tests
