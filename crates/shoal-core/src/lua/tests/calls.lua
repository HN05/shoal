local fake = require("fake")

local tests = {}

local function client_of(transport, on_error)
    return require("shoal").new({ transport = transport, on_error = on_error })
end

function tests.a_callback_and_a_coroutine_send_the_same_request()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = client_of(transport)
    local called
    client.threads.post("s12/t3", { text = "Looks good!" }, function(err, thread)
        called = { err = err, thread = thread }
    end)
    transport:reply("shoal/threads/post", { name = "Review" })
    assert(called.err == nil and called.thread.name == "Review", "the callback missed the result")

    local returned
    shoal.async(function()
        returned = client.threads.post("s12/t3", { text = "Looks good!" })
    end)
    local first, second = transport.requests[1], transport.requests[2]
    assert(second.method == first.method, second.method)
    assert(second.params.thread == "s12/t3" and second.params.text == "Looks good!", "the params differ")
    transport:reply("shoal/threads/post", { name = "Review" })
    assert(returned.name == "Review", "the coroutine missed the result")
end

function tests.a_reference_targets_what_its_selector_does()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = client_of(transport)
    local ref = shoal.selectors.parse("s12/t3")
    client.threads.post(ref, { text = "Looks good!" }, function() end)
    client.threads.list({ space = shoal.selectors.parse("s12") }, function() end)
    assert(transport.requests[1].params.thread == "s12/t3", tostring(transport.requests[1].params.thread))
    assert(transport.requests[2].params.space == "s12", tostring(transport.requests[2].params.space))
end

function tests.a_structured_failure_reaches_the_callback()
    local transport = fake.transport()
    local client = client_of(transport)
    local failure
    client.spaces.status("s999", nil, function(err)
        failure = err
    end)
    transport:fail("shoal/spaces/status", "not_found", "no space s999", { kind = "space" })
    assert(failure.code == "not_found", failure.code)
    assert(failure.message == "no space s999", failure.message)
    assert(failure.details.kind == "space", "the details are lost")
    assert(tostring(failure) == "not_found: no space s999", tostring(failure))
end

function tests.a_failure_stops_the_coroutine_and_reaches_its_handler_once()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = client_of(transport)
    local handled, reached = {}, false
    shoal.async(function()
        client.spaces.status("s999")
        reached = true
        client.spaces.list()
    end, function(err)
        handled[#handled + 1] = err
    end)
    transport:fail("shoal/spaces/status", "not_found")
    assert(not reached, "the coroutine went on after the failure")
    assert(#transport.requests == 1, "the next action ran")
    assert(#handled == 1 and handled[1].code == "not_found", "the handler missed the failure")
end

function tests.the_host_reports_a_failure_without_a_handler()
    local shoal = require("shoal")
    local host = fake.host()
    local transport = fake.transport()
    shoal.setup({ transport = transport })
    shoal.async(function()
        shoal.spaces.status("s999")
    end)
    transport:fail("shoal/spaces/status", "not_found")
    host.run()
    assert(#host.reported == 1 and host.reported[1].code == "not_found", "the host missed the failure")
end

function tests.a_call_without_a_callback_outside_a_coroutine_is_refused()
    local client = client_of(fake.transport())
    local ok, err = pcall(client.spaces.list)
    assert(not ok, "the call went out")
    assert(err.code == "needs_callback", tostring(err))
    assert(string.find(err.message, "shoal.async", 1, true), err.message)
end

function tests.concurrent_requests_complete_in_the_order_of_their_replies()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = client_of(transport)
    local finished = {}
    shoal.async(function()
        local name = client.spaces.status("s1").name
        finished[#finished + 1] = name
    end)
    shoal.async(function()
        local name = client.spaces.status("s2").name
        finished[#finished + 1] = name
    end)
    transport.requests[2].callback(nil, { name = "second" })
    transport.requests[1].callback(nil, { name = "first" })
    assert(finished[1] == "second" and finished[2] == "first", table.concat(finished, ","))
end

function tests.callbacks_run_on_the_hosts_event_loop()
    local host = fake.host()
    local transport = fake.transport()
    local client = client_of(transport)
    local called = false
    client.spaces.list({}, function()
        called = true
    end)
    transport:reply("shoal/spaces/list", {})
    assert(not called, "the callback ran outside the host's loop")
    host.run()
    assert(called, "the callback never ran")
end

function tests.a_cancelled_request_completes_once_the_server_confirms()
    local transport = fake.transport()
    local client = client_of(transport)
    local outcomes = {}
    local request = client.spaces.status("s1", nil, function(err, result)
        outcomes[#outcomes + 1] = { err = err, result = result }
    end)
    request:cancel()
    assert(#transport.cancelled == 1, "the transport was not asked to cancel")
    assert(#outcomes == 0, "the request completed before the server answered")
    transport.requests[1].callback({ code = -32800, message = "the request was cancelled" })
    transport.requests[1].callback(nil, { name = "late" })
    assert(#outcomes == 1, #outcomes)
    assert(outcomes[1].err.code == "cancelled", tostring(outcomes[1].err))
end

function tests.a_cancelled_request_that_finished_keeps_its_outcome()
    local transport = fake.transport()
    local client = client_of(transport)
    local outcome
    local request = client.spaces.status("s1", nil, function(err, result)
        outcome = { err = err, result = result }
    end)
    request:cancel()
    transport:reply("shoal/spaces/status", { name = "done anyway" })
    assert(outcome.err == nil and outcome.result.name == "done anyway", "the outcome was lost")
end

function tests.a_transport_without_a_request_handle_cannot_cancel()
    local transport = fake.transport()
    function transport:request(method, params, callback)
        self.requests[#self.requests + 1] = { method = method, params = params, callback = callback }
    end
    local client = client_of(transport)
    local outcome
    local request = client.spaces.status("s1", nil, function(err, result)
        outcome = { err = err, result = result }
    end)
    local ok, err = pcall(request.cancel, request)
    assert(not ok and err.code == "unsupported", tostring(err))
    transport:reply("shoal/spaces/status", { name = "ran anyway" })
    assert(outcome.result.name == "ran anyway", "the reply was dropped")
end

function tests.cancelling_a_task_stops_it_without_a_report()
    local shoal = require("shoal")
    local host = fake.host()
    local transport = fake.transport()
    shoal.setup({ transport = transport })
    local reached = false
    local task = shoal.async(function()
        shoal.spaces.status("s1")
        reached = true
    end)
    task:cancel()
    assert(#transport.cancelled == 1, "the request was not cancelled")
    transport.requests[1].callback({ code = -32800, message = "the request was cancelled" })
    host.run()
    assert(not reached, "the task went on")
    assert(#host.reported == 0, "a cancellation was reported")
end

function tests.a_protected_call_catches_a_failure_inside_a_coroutine()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = client_of(transport)
    local caught, after
    shoal.async(function()
        local ok, err = shoal.pcall(client.spaces.status, "s999")
        caught = not ok and err.code
        after = client.spaces.list()
    end)
    transport:fail("shoal/spaces/status", "not_found")
    transport:reply("shoal/spaces/list", { { number = 1 } })
    assert(caught == "not_found", tostring(caught))
    assert(after[1].number == 1, "the coroutine stopped")
end

function tests.closing_a_client_fails_its_requests_and_drops_late_replies()
    local transport = fake.transport()
    local client = client_of(transport)
    local outcomes = {}
    client.spaces.list({}, function(err)
        outcomes[#outcomes + 1] = err
    end)
    client:close()
    transport:reply("shoal/spaces/list", {})
    assert(transport.closed, "the transport stays open")
    assert(#outcomes == 1 and outcomes[1].code == "closed", tostring(outcomes[1]))
    local after
    client.spaces.list({}, function(err)
        after = err
    end)
    assert(after.code == "closed", tostring(after))
end

function tests.clients_keep_their_requests_apart()
    local first, second = fake.transport(), fake.transport()
    local one, other = client_of(first), client_of(second)
    local results = {}
    one.spaces.list({}, function(_, result)
        results.one = result
    end)
    other.spaces.list({}, function(_, result)
        results.other = result
    end)
    one:close()
    assert(#first.requests == 1 and #second.requests == 1, "a request went to the other transport")
    second:reply("shoal/spaces/list", { "other" })
    assert(results.other[1] == "other", "closing one client stopped the other")
    assert(not second.closed, "closing one client closed the other's transport")
end

function tests.a_missing_transport_fails_the_call()
    local client = require("shoal").new()
    local failure
    client.spaces.list({}, function(err)
        failure = err
    end)
    assert(failure.code == "unsupported", tostring(failure))
end

function tests.what_a_callback_raises_reaches_the_error_handler()
    local transport = fake.transport()
    local handled = {}
    local client = client_of(transport, function(err)
        handled[#handled + 1] = err
    end)
    client.spaces.list({}, function()
        error("broken callback")
    end)
    transport:reply("shoal/spaces/list", {})
    assert(#handled == 1 and string.find(tostring(handled[1]), "broken callback", 1, true), tostring(handled[1]))
end

return tests
