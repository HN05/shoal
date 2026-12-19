local fake = require("fake")

local tests = {}

---A host with a fake transport and the UI hooks in `ui`, which record
---what they were asked to show; the transport and the record.
local function hosted(ui)
    local transport = fake.transport()
    local shown = {}
    local hooks = {}
    for name, hook in pairs(ui) do
        hooks[name] = function(...)
            shown[#shown + 1] = { hook = name, args = { ... } }
            return hook(...)
        end
    end
    local host = fake.host({
        ui = hooks,
        transport = function()
            return transport
        end,
    })
    return transport, shown, host
end

local function first(items, _, on_choice)
    on_choice(items[1])
end

local function done(_, finished)
    finished(nil)
end

function tests.picking_a_space_attaches_to_it_as_a_keymap_does()
    local transport, shown, host = hosted({ select = first, attach = done })
    local pick = require("shoal").spaces.pick
    pick()
    transport:reply("shoal/spaces/list", { { number = 12, name = "fix login" } })
    host.run()
    assert(shown[1].hook == "select", "no picker was shown")
    assert(shown[1].args[2].format(shown[1].args[1][1]) == "s12 fix login", "the space was not labelled")
    assert(shown[2].hook == "attach" and shown[2].args[1] == "s12", "the picked space was not attached")
    assert(#host.reported == 0, tostring(host.reported[1]))
end

function tests.a_custom_picker_receives_the_space_picked()
    local transport, shown, host = hosted({ select = first, attach = done })
    local picked
    require("shoal").spaces.pick({}, function(err, space)
        picked = space
    end)
    transport:reply("shoal/spaces/list", { { number = 12, name = "fix login" } })
    host.run()
    assert(picked.number == 12, "the callback missed the space")
    assert(#shown == 1, "the action attached despite the callback")
end

function tests.attaching_passes_a_references_selector()
    local _, shown = hosted({ attach = done })
    local shoal = require("shoal")
    shoal.spaces.attach(shoal.selectors.parse("s12"))
    assert(shown[1].args[1] == "s12", tostring(shown[1].args[1]))
end

function tests.picking_a_thread_opens_it()
    local transport, shown, host = hosted({ select = first, open_thread = done })
    require("shoal").threads.pick({ space = "s12" })
    local request = transport:last("shoal/threads/list")
    assert(request.params.space == "s12", "the filter was lost")
    request.callback(nil, { threads = { { selector = "s12/t3", name = "Review" } }, omitted = 0 })
    host.run()
    assert(shown[2].hook == "open_thread" and shown[2].args[1] == "s12/t3", "the thread was not opened")
end

function tests.the_inbox_opens_in_the_hosts_view()
    local transport, shown, host = hosted({ open_inbox = done })
    require("shoal").inbox.open()
    transport:reply("shoal/threads/inbox", { threads = {}, omitted = 0 })
    host.run()
    assert(shown[1].hook == "open_inbox", "the host's inbox was not shown")
end

function tests.the_inbox_falls_back_to_a_picker_of_its_threads()
    local transport, shown, host = hosted({ select = first, open_thread = done })
    require("shoal").inbox.open()
    transport:reply("shoal/threads/inbox", { threads = { { selector = "s3/t1", name = "Question" } }, omitted = 0 })
    host.run()
    assert(shown[1].hook == "select" and shown[2].args[1] == "s3/t1", "the inbox's thread was not opened")
end

function tests.a_host_without_a_picker_reports_the_missing_hook()
    local _, _, host = hosted({})
    require("shoal").spaces.pick()
    host.run()
    assert(host.reported[1].code == "unsupported", tostring(host.reported[1]))
    assert(string.find(host.reported[1].message, "ui.select", 1, true), host.reported[1].message)
end

function tests.data_calls_never_prompt()
    local transport, shown = hosted({ select = first, attach = done })
    require("shoal").spaces.list({}, function() end)
    transport:reply("shoal/spaces/list", { { number = 12, name = "fix login" } })
    assert(#shown == 0, "a data call prompted")
end

return tests
