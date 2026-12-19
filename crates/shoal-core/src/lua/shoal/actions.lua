---Interactive actions, which show the host's native UI. Each works as a
---keymap callback: without a callback it carries out its default, such
---as attaching to the space picked, and the client reports a failure.
---Data calls such as `spaces.list` never prompt.
local errors = require("shoal.errors")
local host = require("shoal.host")
local selectors = require("shoal.selectors")

local function unsupported(hook)
    return errors.new(errors.UNSUPPORTED, "this host offers no ui." .. hook)
end

local function ui()
    return host.get().ui or {}
end

---Run `body(done)` for an action whose caller gave `callback`, else
---report what fails.
local function act(client, callback, body)
    body(function(err, value)
        if callback ~= nil then
            return client:protected(callback, err, value)
        end
        if err ~= nil then
            client:report(err)
        end
    end)
end

---The table of an action's options, ignoring what a keymap passes.
local function options(opts)
    if type(opts) == "table" then
        return opts
    end
    return {}
end

local function callback_of(callback)
    if type(callback) == "function" then
        return callback
    end
    return nil
end

---Let the user pick among the items `list(done)` gives, with `format`.
local function pick(prompt, list, format, done)
    local select = ui().select
    if select == nil then
        return done(unsupported("select"))
    end
    list(function(err, items)
        if err ~= nil then
            return done(err)
        end
        select(items, { prompt = prompt, format = format }, function(item)
            done(nil, item)
        end)
    end)
end

local function space_selector(space)
    return "s" .. tostring(space.number)
end

local actions = {}

---Give `client` its actions.
---@param client shoal.Client
function actions.install(client)
    ---Show the agent of `space`.
    ---@param space string|shoal.SelectorRef
    ---@param callback? fun(err: shoal.Error?)
    function client.spaces.attach(space, callback)
        callback = callback_of(callback)
        act(client, callback, function(done)
            local attach = ui().attach
            if attach == nil then
                return done(unsupported("attach"))
            end
            attach(selectors.encode(space), done)
        end)
    end

    ---Pick a space, then pass it to `callback`, else attach to it.
    ---@param opts? {question?: shoal.Question}
    ---@param callback? fun(err: shoal.Error?, space: shoal.Space?)
    function client.spaces.pick(opts, callback)
        opts, callback = options(opts), callback_of(callback)
        act(client, callback, function(done)
            local function list(listed)
                client.spaces.list({ question = opts.question }, listed)
            end
            local function format(space)
                return space_selector(space) .. " " .. tostring(space.name)
            end
            pick("Space", list, format, function(err, space)
                if err ~= nil or space == nil or callback ~= nil then
                    return done(err, space)
                end
                client.spaces.attach(space_selector(space), done)
            end)
        end)
    end

    local function open_thread(thread, done)
        local open = ui().open_thread
        if open == nil then
            return done(unsupported("open_thread"))
        end
        open(thread.selector, done)
    end

    local function format_thread(thread)
        return thread.selector .. " " .. thread.name
    end

    ---Pick a thread, then pass it to `callback`, else open it.
    ---@param opts? {space?: string|shoal.SelectorRef, state?: shoal.ThreadState}
    ---@param callback? fun(err: shoal.Error?, thread: shoal.Thread?)
    function client.threads.pick(opts, callback)
        opts, callback = options(opts), callback_of(callback)
        act(client, callback, function(done)
            local function list(listed)
                client.threads.list({ space = opts.space, state = opts.state }, function(err, listing)
                    listed(err, listing and listing.threads)
                end)
            end
            pick("Thread", list, format_thread, function(err, thread)
                if err ~= nil or thread == nil or callback ~= nil then
                    return done(err, thread)
                end
                open_thread(thread, done)
            end)
        end)
    end

    ---Show the inbox: the host's own view of it, else a picker of its
    ---threads that opens the one picked.
    ---@param callback? fun(err: shoal.Error?)
    local function open_inbox(_, callback)
        callback = callback_of(callback)
        act(client, callback, function(done)
            client.threads.inbox({}, function(err, listing)
                if err ~= nil then
                    return done(err)
                end
                local view = ui().open_inbox
                if view ~= nil then
                    return view(listing, done)
                end
                if ui().select == nil or ui().open_thread == nil then
                    return done(unsupported("open_inbox"))
                end
                ui().select(listing.threads, { prompt = "Inbox", format = format_thread }, function(thread)
                    if thread == nil then
                        return done(nil)
                    end
                    open_thread(thread, done)
                end)
            end)
        end)
    end

    client.inbox = { open = open_inbox }
end

return actions
