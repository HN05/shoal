-- `require("shoal")` over the stream transport against an isolated `shoal
-- rpc` session. Each test takes the library set up on a session of its
-- own, a function that delivers what the session sent next, one that ends
-- the connection as a process exit does, and a workspace's selector.
local tests = {}

local function wait_for(pump, condition)
    for _ = 1, 100 do
        if condition() then
            return
        end
        pump()
    end
    error("the session never brought what the test waits for")
end

local function fail_on(err)
    error(tostring(err), 0)
end

function tests.a_callback_and_a_coroutine_resolve_the_same_space(shoal, pump, _, space)
    local by_callback, by_coroutine
    shoal.selectors.resolve(space, function(err, collection)
        assert(err == nil, tostring(err))
        by_callback = collection:one()
    end)
    shoal.async(function()
        by_coroutine = shoal.selectors.resolve(shoal.selectors.parse(space)):one()
    end, fail_on)
    wait_for(pump, function()
        return by_callback and by_coroutine
    end)
    assert(by_callback.entity.kind == "space", by_callback.entity.kind)
    assert(by_coroutine.selector == by_callback.selector, by_coroutine.selector)
end

function tests.a_failure_stops_the_coroutine_with_its_code(shoal, pump)
    local failure, reached = nil, false
    shoal.async(function()
        shoal.threads.show("s999999/t1")
        reached = true
    end, function(err)
        failure = err
    end)
    wait_for(pump, function()
        return failure
    end)
    assert(failure.code == shoal.errors.server.NOT_FOUND, tostring(failure))
    assert(not reached, "the coroutine went on")
end

function tests.concurrent_requests_each_get_their_reply(shoal, pump, _, space)
    local replies = {}
    for i = 1, 3 do
        shoal.async(function()
            local listed = shoal.threads.list({ space = space })
            replies[i] = listed.omitted
        end, fail_on)
    end
    wait_for(pump, function()
        return replies[1] and replies[2] and replies[3]
    end)
end

function tests.a_subscription_brings_keyed_records(shoal, pump, _, space)
    local snapshot, initial = nil, {}
    local raw = shoal.subscriptions.subscribe({ topics = { "spaces" } }, function(err, event)
        assert(err == nil, tostring(err))
        snapshot = snapshot or event
    end)
    shoal.on("space.changed", { initial = true }, function(record, key)
        initial[#initial + 1] = key
    end)
    wait_for(pump, function()
        return snapshot and #initial > 0
    end)
    assert(snapshot.kind == "snapshot", snapshot.kind)
    local record = snapshot.records[1]
    assert(record.kind == "space" and record.key.kind == "space" and type(record.key.id) == "string", "a record lacks its key")
    assert(initial[1].kind == "space", initial[1].kind)
    raw:close()
end

---Open a thread to `space` and wait for a post after its first one: the
---request, and the outcome it completes with.
local function awaiting(shoal, pump, space)
    local opened
    shoal.threads.open({ name = "Wait", body = "Anyone?", to = space }, function(err, thread)
        assert(err == nil, tostring(err))
        opened = thread
    end)
    wait_for(pump, function()
        return opened
    end)
    local outcome = {}
    local request = shoal.threads.await_post(opened.selector, { after = opened.posts[1].id }, function(err, result)
        outcome.err, outcome.result, outcome.done = err, result, true
    end)
    return request, outcome
end

function tests.a_cancelled_wait_completes_once_the_session_confirms(shoal, pump, _, space)
    local request, outcome = awaiting(shoal, pump, space)
    request:cancel()
    wait_for(pump, function()
        return outcome.done
    end)
    assert(outcome.err.code == "cancelled", tostring(outcome.err))
end

function tests.a_lost_session_fails_what_waits_and_reconnects(shoal, pump, sever, space)
    local _, outcome = awaiting(shoal, pump, space)
    local snapshots = 0
    shoal.subscriptions.subscribe({ topics = { "threads" } }, function(err, event)
        assert(err == nil, tostring(err))
        if event.kind == "snapshot" then
            snapshots = snapshots + 1
        end
    end)
    local changed = 0
    shoal.on("thread.changed", function()
        changed = changed + 1
    end)
    wait_for(pump, function()
        return snapshots == 1
    end)
    sever()
    assert(outcome.err.code == "disconnected", tostring(outcome.err))
    wait_for(pump, function()
        return snapshots == 2
    end)
    assert(changed == 0, "an unchanged thread was reported after the reconnect")
end

return tests
