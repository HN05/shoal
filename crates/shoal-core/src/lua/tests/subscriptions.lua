local fake = require("fake")

local tests = {}

local function client_with(transport, on_error)
    return require("shoal").new({ transport = transport, on_error = on_error })
end

local function recorder()
    local seen = {}
    return seen, function(err, event)
        seen[#seen + 1] = { err = err, event = event }
    end
end

function tests.a_subscription_delivers_a_snapshot_changes_and_removals()
    local transport = fake.transport()
    local client = client_with(transport)
    local seen, record = recorder()
    client.subscriptions.subscribe({ topics = { "threads" } }, record)
    assert(transport.subscriptions[1].topics[1] == "threads", "the topics were not sent")
    transport:update(fake.snapshot({ fake.thread("1", "first") }))
    transport:update({ kind = "changed", record = fake.thread("1", "renamed") })
    transport:update({ kind = "removed", key = { kind = "thread", id = "1" } })
    transport:update(fake.snapshot({}, true))
    assert(seen[1].event.kind == "snapshot" and seen[1].event.records[1].key.id == "1", "the snapshot was lost")
    assert(seen[2].event.kind == "changed" and seen[2].event.record.record.name == "renamed", "the change was lost")
    assert(seen[3].event.kind == "removed" and seen[3].event.key.id == "1", "the removal was lost")
    assert(seen[4].event.resynced == true, "the resynchronization flag was lost")
end

function tests.listeners_of_the_same_topics_share_one_subscription()
    local transport = fake.transport()
    local client = client_with(transport)
    local first, record_first = recorder()
    local second, record_second = recorder()
    local one = client.subscriptions.subscribe({ topics = { "threads", "spaces" } }, record_first)
    transport:update(fake.snapshot({ fake.thread("1", "first") }))
    local other = client.subscriptions.subscribe({ topics = { "spaces", "threads" } }, record_second)
    assert(#transport.subscriptions == 1, "the listeners did not share a subscription")
    assert(second[1].event.kind == "snapshot" and second[1].event.records[1].key.id == "1", "the late listener missed the snapshot")
    one:close()
    transport:update({ kind = "changed", record = fake.thread("2", "second") })
    assert(#first == 1, "a closed listener heard a change")
    assert(second[2].event.record.key.id == "2", "closing one listener stopped the other")
    assert(transport:open_subscriptions() == 1, "the subscription closed with a listener left")
    other:close()
    assert(transport:open_subscriptions() == 0, "the subscription outlived its listeners")
end

function tests.an_event_handler_starts_silently_by_default()
    local transport = fake.transport()
    local client = client_with(transport)
    local names = {}
    client.on("thread.changed", function(thread)
        names[#names + 1] = thread.name
    end)
    assert(transport.subscriptions[1].topics[1] == "threads", "the event subscribed another topic")
    transport:update(fake.snapshot({ fake.thread("1", "existing") }))
    transport:update({ kind = "changed", record = fake.thread("1", "renamed") })
    assert(#names == 1 and names[1] == "renamed", table.concat(names, ","))
end

function tests.an_initial_handler_hears_each_existing_record_once()
    local transport = fake.transport()
    local client = client_with(transport)
    local early, late = {}, {}
    client.on("approval.requested", { initial = true }, function(approval)
        early[#early + 1] = approval.key
    end)
    transport:update(fake.snapshot({ fake.approval("a"), fake.thread("1", "other kind") }))
    client.on("approval.requested", { initial = true }, function(approval)
        late[#late + 1] = approval.key
    end)
    assert(#transport.subscriptions == 1, "the handlers did not share a subscription")
    assert(#early == 1 and early[1] == "a", table.concat(early, ","))
    assert(#late == 1 and late[1] == "a", table.concat(late, ","))
end

function tests.a_request_is_heard_as_it_appears_only()
    local transport = fake.transport()
    local client = client_with(transport)
    local requested = {}
    client.on("approval.requested", function(approval)
        requested[#requested + 1] = approval.key
    end)
    transport:update(fake.snapshot({}))
    transport:update({ kind = "changed", record = fake.approval("a") })
    transport:update({ kind = "changed", record = fake.approval("a") })
    assert(#requested == 1, #requested)
end

function tests.a_resynchronization_reports_only_what_differs()
    local transport = fake.transport()
    local client = client_with(transport)
    local changed, removed = {}, {}
    client.on("thread.changed", function(thread, key)
        changed[#changed + 1] = key.id .. "=" .. thread.name
    end)
    client.on("thread.removed", function(thread, key)
        removed[#removed + 1] = key.id .. "=" .. thread.name
    end)
    transport:update(fake.snapshot({ fake.thread("1", "same"), fake.thread("2", "old"), fake.thread("3", "gone") }))
    transport:update(fake.snapshot({ fake.thread("1", "same"), fake.thread("2", "new"), fake.thread("4", "added") }, true))
    table.sort(changed)
    assert(table.concat(changed, ",") == "2=new,4=added", table.concat(changed, ","))
    assert(table.concat(removed, ",") == "3=gone", table.concat(removed, ","))
    transport:update(fake.snapshot({ fake.thread("1", "same"), fake.thread("2", "new"), fake.thread("4", "added") }, true))
    assert(#changed == 2 and #removed == 1, "an unchanged snapshot was reported")
end

function tests.an_ended_subscription_fails_its_listeners()
    local transport = fake.transport()
    local reported = {}
    local client = client_with(transport, function(err)
        reported[#reported + 1] = err
    end)
    local seen, record = recorder()
    client.subscriptions.subscribe({ topics = { "threads" } }, record)
    client.on("thread.changed", function() end)
    transport:update({ kind = "ended", message = "the scope was revoked", failure = { code = "scope_denied" } })
    assert(seen[1].err.code == "scope_denied" and seen[1].err.message == "the scope was revoked", tostring(seen[1].err))
    assert(#reported == 1 and reported[1].code == "scope_denied", "the event handler's failure was not reported")
end

function tests.an_unknown_event_is_refused()
    local client = client_with(fake.transport())
    local ok, err = pcall(client.on, "thread.exploded", function() end)
    assert(not ok and err.code == "invalid_argument", tostring(err))
    assert(string.find(err.message, "thread.changed", 1, true), err.message)
    assert(#require("shoal").events > 0, "the events are not listed")
end

function tests.registering_again_under_an_id_replaces_the_handler()
    local transport = fake.transport()
    local client = client_with(transport)
    local calls = 0
    for _ = 1, 3 do
        client.on("thread.changed", { id = "notify" }, function()
            calls = calls + 1
        end)
    end
    transport:update(fake.snapshot({}))
    transport:update({ kind = "changed", record = fake.thread("1", "new") })
    assert(calls == 1, calls)
    assert(transport:open_subscriptions() == 1, transport:open_subscriptions())
end

function tests.a_failing_handler_leaves_the_others_their_events()
    local transport = fake.transport()
    local reported = {}
    local client = client_with(transport, function(err)
        reported[#reported + 1] = err
    end)
    local heard = false
    client.on("thread.changed", function()
        error("broken handler")
    end)
    client.on("thread.changed", function()
        heard = true
    end)
    transport:update(fake.snapshot({}))
    transport:update({ kind = "changed", record = fake.thread("1", "new") })
    assert(heard, "the second handler missed the event")
    assert(#reported == 1, #reported)
end

function tests.closing_a_client_ends_its_subscriptions()
    local transport = fake.transport()
    local client = client_with(transport)
    local seen, record = recorder()
    client.subscriptions.subscribe({ topics = { "threads" } }, record)
    client:close()
    transport.subscriptions[1].callback(nil, fake.snapshot({}))
    assert(transport.subscriptions[1].closed, "the subscription stayed open")
    assert(#seen == 0, "a closed client delivered an update")
end

function tests.every_topic_names_the_kind_of_its_records()
    local constants = require("shoal.generated.constants")
    local topics = require("shoal.events").topics
    local covered = {}
    for _, topic in pairs(topics) do
        covered[topic] = true
    end
    for _, topic in pairs(constants.subscriptions.topic) do
        assert(covered[topic], "no kind of record comes with the topic " .. topic)
    end
end

return tests
