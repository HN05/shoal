-- The stream transport against a fake session. Its codec stands each
-- message in for a token, so the tests read the frames without JSON.
local constants = require("shoal.generated.constants")
local stream = require("shoal.stream")

local tests = {}

---A fake adapter whose sessions record each message the transport writes.
local function adapter()
    local messages = {}
    local fake = { sessions = {}, refuse = false }

    function fake.encode(value)
        messages[#messages + 1] = value
        return "#" .. #messages
    end

    function fake.decode(text)
        return messages[tonumber(string.sub(text, 2))]
    end

    function fake.connect(on_data, on_closed)
        if fake.refuse then
            return nil, "shoal is not installed"
        end
        local session = { written = {}, closed = false, on_data = on_data, on_closed = on_closed, pending = "" }
        fake.sessions[#fake.sessions + 1] = session
        function session.frame(message)
            local body = fake.encode(message)
            return "Content-Length: " .. #body .. "\r\n\r\n" .. body
        end
        function session.send(message)
            on_data(session.frame(message))
        end
        ---The message of each complete frame written so far.
        function session.messages()
            local found = {}
            local text = table.concat(session.written)
            for body in string.gmatch(text, "\r\n\r\n(#%d+)") do
                found[#found + 1] = fake.decode(body)
            end
            return found
        end
        function session.last(method)
            local all = session.messages()
            for i = #all, 1, -1 do
                if all[i].method == method then
                    return all[i]
                end
            end
            error("the session received no " .. method)
        end
        return {
            write = function(bytes)
                session.written[#session.written + 1] = bytes
            end,
            close = function()
                session.closed = true
            end,
        }
    end

    return fake
end

local function ready(session)
    local initialize = session.last("shoal/initialize")
    session.send({ id = initialize.id, result = { protocol = constants.PROTOCOL } })
end

function tests.a_request_waits_for_the_session_to_initialize()
    local fake = adapter()
    local transport = stream.new(fake)
    assert(#fake.sessions == 0, "the transport connected before a request")
    local result
    transport:request("shoal/spaces/list", {}, function(err, value)
        result = value
    end)
    local session = fake.sessions[1]
    local sent = session.messages()
    assert(#sent == 1 and sent[1].method == "shoal/initialize", "a request went out before initialize")
    assert(sent[1].params.protocol == constants.PROTOCOL, sent[1].params.protocol)
    ready(session)
    local request = session.last("shoal/spaces/list")
    session.send({ id = request.id, result = { "space" } })
    assert(result[1] == "space", "the result was lost")
end

function tests.a_failed_initialization_fails_what_waits()
    local fake = adapter()
    local transport = stream.new(fake)
    local failure, ended
    transport:request("shoal/spaces/list", {}, function(err)
        failure = err
    end)
    transport:subscribe({ "threads" }, function(err)
        ended = err
    end)
    local session = fake.sessions[1]
    local data = { code = "protocol_mismatch", details = { kind = "protocol_mismatch", client = "0.0" } }
    session.send({ id = session.last("shoal/initialize").id, error = { code = 1, message = "another protocol", data = data } })
    assert(failure.code == "protocol_mismatch" and failure.details.client == "0.0", tostring(failure))
    assert(ended.code == "protocol_mismatch", tostring(ended))
    assert(#fake.sessions == 1, "the failed session was retried")
    assert(session.closed, "the failed session stays open")
end

function tests.frames_split_and_joined_are_read_whole()
    local fake = adapter()
    local transport = stream.new(fake)
    local results = {}
    for i = 1, 2 do
        transport:request("shoal/spaces/status", { space = "s" .. i }, function(_, value)
            results[#results + 1] = value
        end)
    end
    local session = fake.sessions[1]
    ready(session)
    local all = session.messages()
    local text = session.frame({ id = all[2].id, result = "one" }) .. session.frame({ id = all[3].id, result = "two" })
    session.on_data(string.sub(text, 1, 5))
    session.on_data(string.sub(text, 6, 30))
    session.on_data(string.sub(text, 31))
    assert(results[1] == "one" and results[2] == "two", table.concat(results, ","))
end

function tests.cancelling_a_sent_request_asks_the_session()
    local fake = adapter()
    local transport = stream.new(fake)
    local outcomes = {}
    local sent = transport:request("shoal/threads/await_post", {}, function(err)
        outcomes[#outcomes + 1] = err
    end)
    local session = fake.sessions[1]
    ready(session)
    sent:cancel()
    local request = session.last("shoal/threads/await_post")
    assert(session.last("$/cancelRequest").params.id == request.id, "the cancellation named another request")
    assert(#outcomes == 0, "the request completed before the session answered")
    session.send({ id = request.id, error = { code = -32800, message = "the request was cancelled" } })
    assert(outcomes[1].code == -32800, tostring(outcomes[1].code))
end

function tests.cancelling_a_queued_request_never_sends_it()
    local fake = adapter()
    local transport = stream.new(fake)
    local outcome
    local sent = transport:request("shoal/spaces/list", {}, function(err)
        outcome = err
    end)
    sent:cancel()
    local session = fake.sessions[1]
    ready(session)
    assert(outcome.code == "cancelled", tostring(outcome))
    for _, message in ipairs(session.messages()) do
        assert(message.method ~= "shoal/spaces/list", "the cancelled request went out")
    end
end

function tests.a_reconnect_fails_requests_and_subscribes_again()
    local fake = adapter()
    local transport = stream.new(fake)
    local updates, failure = {}, nil
    transport:subscribe({ "threads" }, function(err, update)
        updates[#updates + 1] = err or update
    end)
    local first = fake.sessions[1]
    ready(first)
    first.send({ id = first.last("shoal/subscriptions/subscribe").id, result = { subscription = "1" } })
    first.send({ method = "shoal/subscriptions/update", params = { subscription = "1", update = { kind = "snapshot", records = {} } } })
    transport:request("shoal/spaces/list", {}, function(err)
        failure = err
    end)
    first.on_closed("the process exited")
    assert(failure.code == "disconnected", tostring(failure))
    local second = fake.sessions[2]
    assert(second ~= nil, "the transport did not reconnect")
    assert(second.messages()[1].method == "shoal/initialize", "the new session was not initialized first")
    ready(second)
    local subscribe = second.last("shoal/subscriptions/subscribe")
    assert(subscribe.params.topics[1] == "threads", "the subscription was not renewed")
    second.send({ id = subscribe.id, result = { subscription = "7" } })
    second.send({ method = "shoal/subscriptions/update", params = { subscription = "7", update = { kind = "snapshot", records = {} } } })
    assert(#updates == 2 and updates[2].kind == "snapshot", "the renewed subscription brought no snapshot")
end

function tests.closing_a_subscription_unsubscribes_and_drops_later_updates()
    local fake = adapter()
    local transport = stream.new(fake)
    local updates = 0
    local subscription = transport:subscribe({ "threads" }, function()
        updates = updates + 1
    end)
    local session = fake.sessions[1]
    ready(session)
    session.send({ id = session.last("shoal/subscriptions/subscribe").id, result = { subscription = "1" } })
    subscription:close()
    assert(session.last("shoal/subscriptions/unsubscribe").params.subscription == "1", "no unsubscribe went out")
    session.send({ method = "shoal/subscriptions/update", params = { subscription = "1", update = { kind = "snapshot", records = {} } } })
    assert(updates == 0, "an update followed the close")
end

function tests.a_session_that_cannot_start_fails_the_request()
    local fake = adapter()
    fake.refuse = true
    local failure
    stream.new(fake):request("shoal/spaces/list", {}, function(err)
        failure = err
    end)
    assert(failure.code == "disconnected" and string.find(failure.message, "not installed", 1, true), tostring(failure))
end

function tests.closing_the_transport_closes_its_session()
    local fake = adapter()
    local transport = stream.new(fake)
    transport:request("shoal/spaces/list", {}, function() end)
    transport:close()
    assert(fake.sessions[1].closed, "the session stays open")
    local failure
    transport:request("shoal/spaces/list", {}, function(err)
        failure = err
    end)
    assert(failure.code == "closed", tostring(failure))
end

return tests
