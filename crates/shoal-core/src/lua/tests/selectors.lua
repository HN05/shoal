local fake = require("fake")

local tests = {}

local function resolved(selector, kind)
    return { selector = selector, entity = { kind = kind } }
end

---Resolve `targets` in a coroutine against a fresh client; the
---transport, and a function that gives what the coroutine returned or
---raised.
local function resolving(targets, opts, use)
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = shoal.new({ transport = transport })
    local outcome = {}
    shoal.async(function()
        local collection = client.selectors.resolve(targets, opts)
        outcome.collection = collection
        outcome.value = use and use(collection)
    end, function(err)
        outcome.err = err
    end)
    return transport, outcome
end

function tests.parsing_needs_no_connection_and_keeps_identifiers_exact()
    local shoal = require("shoal")
    local ref = shoal.selectors.parse("s12/t3")
    assert(ref.kind == "thread" and ref.number == "3" and ref.owner == "s12", tostring(ref))
    assert(tostring(ref) == "s12/t3", tostring(ref))
    local relative = shoal.selectors.parse("t3")
    assert(relative.owner == nil, relative.owner)
    local wide = shoal.selectors.parse("a18446744073709551615")
    assert(wide.number == "18446744073709551615", wide.number)
    local none, refusal = shoal.selectors.parse("x12")
    assert(none == nil and refusal == "prefix", tostring(refusal))
end

function tests.one_selector_resolves_to_a_collection_of_one()
    local transport, outcome = resolving("s12/t3", nil, function(collection)
        return collection:one()
    end)
    local request = transport:last("shoal/spaces/resolve")
    assert(request.params.selector == "s12/t3", request.params.selector)
    request.callback(nil, resolved("s12/t3", "thread"))
    assert(outcome.collection.total == 1, outcome.collection.total)
    assert(outcome.value.entity.kind == "thread", outcome.value.entity.kind)
end

function tests.a_reference_resolves_as_its_string_does()
    local shoal = require("shoal")
    local transport = resolving(shoal.selectors.parse("s12/t3"))
    assert(transport:last("shoal/spaces/resolve").params.selector == "s12/t3", "the reference was not sent as its selector")
end

function tests.a_relative_selector_takes_the_space_given()
    local transport = resolving("t3", { space = "s12" })
    local params = transport:last("shoal/spaces/resolve").params
    assert(params.selector == "t3" and params.space == "s12", params.space)
end

function tests.a_set_resolves_through_one_page()
    local transport, outcome = resolving("s12/t:open", { limit = 2 })
    local request = transport:last("shoal/spaces/resolve_set")
    assert(request.params.selectors[1] == "s12/t:open" and request.params.limit == 2, "the set was not sent")
    request.callback(nil, { members = { resolved("s12/t1", "thread"), resolved("s12/t2", "thread") }, total = 3, next = "s12/t2" })
    assert(outcome.collection.total == 3 and outcome.collection.next == "s12/t2", "the page was lost")
    assert(#outcome.collection.members == 2, #outcome.collection.members)
end

local function one_of(members, total, partial)
    local transport, outcome = resolving("s12/t:open", nil, function(collection)
        return collection:one()
    end)
    transport:last("shoal/spaces/resolve_set").callback(nil, { members = members, total = total, partial = partial })
    return outcome
end

function tests.one_member_of_a_set_is_its_only_one()
    local outcome = one_of({ resolved("s12/t1", "thread") }, 1)
    assert(outcome.value.selector == "s12/t1", tostring(outcome.err))
end

function tests.one_refuses_an_empty_set()
    local outcome = one_of({}, 0)
    assert(outcome.err.code == "not_one" and outcome.err.details.total == 0, tostring(outcome.err))
end

function tests.one_refuses_several_members()
    local outcome = one_of({ resolved("s12/t1", "thread"), resolved("s12/t2", "thread") }, 2)
    assert(outcome.err.code == "not_one" and outcome.err.details.total == 2, tostring(outcome.err))
end

function tests.one_counts_the_members_of_every_page()
    local outcome = one_of({ resolved("s12/t1", "thread") }, 2)
    assert(outcome.err.code == "not_one", tostring(outcome.err))
end

function tests.one_refuses_a_partial_result()
    local outcome = one_of({ resolved("s12/t1", "thread") }, 1, { "pr" })
    assert(outcome.err.code == "not_one" and outcome.err.details.partial[1] == "pr", tostring(outcome.err))
end

function tests.a_lookup_failure_keeps_its_code()
    local transport, outcome = resolving("s999/t1")
    transport:fail("shoal/spaces/resolve", "not_found", "no thread s999/t1")
    assert(outcome.err.code == "not_found", tostring(outcome.err))
end

function tests.a_scope_failure_of_a_set_keeps_its_details()
    local transport, outcome = resolving("s3/t:open")
    transport:fail("shoal/spaces/resolve_set", "scope_denied", "outside the scope", { spaces = { "s3" } })
    assert(outcome.err.code == "scope_denied" and outcome.err.details.spaces[1] == "s3", tostring(outcome.err))
end

function tests.a_selector_of_the_wrong_kind_fails_on_the_server()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = shoal.new({ transport = transport })
    local failure
    client.threads.post(shoal.selectors.parse("s12"), { text = "hi" }, function(err)
        failure = err
    end)
    assert(transport:last("shoal/threads/post").params.thread == "s12", "the reference was changed")
    transport:fail("shoal/threads/post", "invalid_target", "s12 is a space, not a thread")
    assert(failure.code == "invalid_target", tostring(failure))
end

function tests.resolving_with_a_callback_gives_the_same_collection()
    local shoal = require("shoal")
    local transport = fake.transport()
    local client = shoal.new({ transport = transport })
    local collection
    client.selectors.resolve("s12/t3", function(err, result)
        collection = result
    end)
    transport:reply("shoal/spaces/resolve", resolved("s12/t3", "thread"))
    assert(collection:one().selector == "s12/t3", "the callback missed the collection")
end

return tests
