local fake = require("fake")

local tests = {}

---A host whose default transport counts how often it was created.
local function counting_host(fields)
    local created = {}
    fields = fields or {}
    fields.transport = function()
        local transport = fake.transport()
        created[#created + 1] = transport
        return transport
    end
    fake.host(fields)
    return created
end

function tests.loading_setting_up_and_parsing_open_no_connection()
    local created = counting_host()
    local shoal = require("shoal")
    shoal.setup()
    shoal.selectors.parse("s12/t3")
    assert(#created == 0, "a transport was created before an operation")
    shoal.spaces.list({}, function() end)
    shoal.spaces.list({}, function() end)
    assert(#created == 1, #created)
    assert(#created[1].requests == 2, "the requests did not share the transport")
end

function tests.the_first_call_creates_the_default_client_without_setup()
    local created = counting_host()
    require("shoal").spaces.list({}, function() end)
    assert(#created == 1 and created[1].requests[1].method == "shoal/spaces/list", "no default client")
end

function tests.setup_refuses_an_unknown_option()
    local shoal = require("shoal")
    local ok, err = pcall(shoal.setup, { transprot = fake.transport() })
    assert(not ok and err.code == "invalid_argument", tostring(err))
    assert(string.find(err.message, "transprot", 1, true), err.message)
end

function tests.setup_refuses_an_option_of_the_wrong_type()
    local ok, err = pcall(require("shoal").setup, { on_error = "print" })
    assert(not ok and string.find(err.message, "on_error", 1, true), tostring(err))
end

function tests.setup_passes_a_host_option_to_the_host()
    local applied = {}
    counting_host({
        options = {
            editor = function(value)
                if type(value) ~= "table" then
                    return false, "must be a table"
                end
                applied[#applied + 1] = value
                return true
            end,
        },
    })
    local shoal = require("shoal")
    shoal.setup({ editor = { split = "right" } })
    assert(applied[1].split == "right", "the host missed its option")
    local ok, err = pcall(shoal.setup, { editor = "right" })
    assert(not ok and string.find(err.message, "must be a table", 1, true), tostring(err))
end

function tests.setting_up_again_with_the_same_transport_keeps_the_client()
    local shoal = require("shoal")
    local transport = fake.transport()
    shoal.setup({ transport = transport })
    shoal.on("thread.changed", function() end)
    local reported = {}
    shoal.setup({
        transport = transport,
        on_error = function(err)
            reported[#reported + 1] = err
        end,
    })
    assert(not transport.closed, "the transport was closed")
    assert(transport:open_subscriptions() == 1, "the subscription was dropped or doubled")
    shoal.async(function()
        shoal.spaces.status("s999")
    end)
    transport:fail("shoal/spaces/status", "not_found")
    assert(#reported == 1, "the new error handler was not used")
end

function tests.another_transport_replaces_the_default_client()
    local shoal = require("shoal")
    local old, new = fake.transport(), fake.transport()
    shoal.setup({ transport = old })
    local keymap = shoal.spaces.list
    local outcome
    shoal.spaces.list({}, function(err)
        outcome = err
    end)
    shoal.on("thread.changed", function() end)
    shoal.setup({ transport = new })
    assert(old.closed and old:open_subscriptions() == 0, "the old client kept its resources")
    old:reply("shoal/spaces/list", {})
    keymap({}, function() end)
    assert(#new.requests == 1, "the keymap missed the new default client")
    assert(outcome.code == "closed", "a late reply reached the old request")
    assert(#new.subscriptions == 0, "the old client's handler moved to the new client")
end

function tests.independent_clients_outlast_a_reconfigured_default()
    local shoal = require("shoal")
    local default, replacement = fake.transport(), fake.transport()
    local first, second = fake.transport(), fake.transport()
    shoal.setup({ transport = default })
    local one, other = shoal.new({ transport = first }), shoal.new({ transport = second })
    local heard = {}
    for name, client in pairs({ default = shoal, one = one, other = other }) do
        client.on("thread.changed", function(thread)
            heard[#heard + 1] = name .. "=" .. thread.name
        end)
    end
    for _, transport in ipairs({ default, first, second }) do
        transport:update(fake.snapshot({}))
    end
    shoal.setup({ transport = replacement })
    one:close()
    for _, transport in ipairs({ default, first, second }) do
        for _, subscription in ipairs(transport.subscriptions) do
            subscription.callback(nil, { kind = "changed", record = fake.thread("1", "late") })
        end
    end
    assert(table.concat(heard, ",") == "other=late", table.concat(heard, ","))
    assert(default.closed and first.closed and not second.closed, "a close reached another client")
end

function tests.a_host_adds_its_own_module()
    counting_host({ modules = { editor = { ask = function() return "asked" end } } })
    assert(require("shoal").editor.ask() == "asked", "the host's module is missing")
    local ok, err = pcall(require("shoal.host").set, { modules = { spaces = {} } })
    assert(not ok and string.find(err.message, "spaces", 1, true), tostring(err))
end

function tests.a_missing_host_capability_is_named()
    local shoal = require("shoal")
    local ok, err = pcall(require("shoal.host").set, { transprot = function() end })
    assert(not ok and string.find(err.message, "transprot", 1, true), tostring(err))
    local failure
    shoal.spaces.list({}, function(e)
        failure = e
    end)
    assert(failure.code == "unsupported" and string.find(failure.message, "transport", 1, true), tostring(failure))
end

return tests
