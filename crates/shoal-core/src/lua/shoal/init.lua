---Shoal's portable Lua client. Each function under a subject, such as
---`shoal.spaces.list`, calls the default client, which `shoal.setup`
---configures and the first call creates otherwise. Loading the module,
---setting options and parsing selectors open no connection.
local async = require("shoal.async")
local client = require("shoal.client")
local constants = require("shoal.generated.constants")
local errors = require("shoal.errors")
local events = require("shoal.events")
local host = require("shoal.host")
local selectors = require("shoal.selectors")

---The options `shoal.setup` and `shoal.new` share, by their type.
local OPTIONS = { transport = "table", on_error = "function" }

local shoal = {
    constants = constants,
    errors = errors,
    PROTOCOL = constants.PROTOCOL,
}

---@type shoal.Client?
local default

---The default client, created on first use.
---@return shoal.Client
local function current()
    if default == nil then
        default = client.new({})
    end
    return default
end

local function invalid(message)
    error(errors.new(errors.INVALID_ARGUMENT, message), 3)
end

---Check `opts` against the shared options, and pass each other key to
---`other(key, value)`.
local function checked(name, opts, other)
    if opts == nil then
        return {}
    end
    if type(opts) ~= "table" then
        invalid(name .. " takes a table of options")
    end
    for key, value in pairs(opts) do
        local expected = OPTIONS[key]
        if expected == nil then
            other(key, value)
        elseif type(value) ~= expected then
            invalid(name .. "'s " .. key .. " must be a " .. expected)
        end
    end
    return opts
end

---A client of its own, with the same functions as the module: its
---requests, handlers and subscriptions stay apart from every other
---client's. Constructing it opens no connection.
---@param opts? {transport?: shoal.Transport, on_error?: fun(err: any, traceback: string?)}
---@return shoal.Client
function shoal.new(opts)
    opts = checked("shoal.new", opts, function(key)
        invalid("shoal.new has no option " .. tostring(key))
    end)
    return client.new(opts)
end

---Configure the default client and the host's options, such as `editor`.
---Setting up again with the same transport keeps the client with its
---subscriptions. Another transport replaces it: the earlier client closes,
---with the handles it gave.
---@param opts? {transport?: shoal.Transport, on_error?: fun(err: any, traceback: string?), [string]: any}
function shoal.setup(opts)
    local configure = host.get().options or {}
    local hosted = {}
    opts = checked("shoal.setup", opts, function(key, value)
        if configure[key] == nil then
            invalid("shoal.setup has no option " .. tostring(key))
        end
        hosted[key] = value
    end)
    for key, value in pairs(hosted) do
        local ok, message = configure[key](value)
        if not ok then
            invalid("shoal.setup's " .. key .. ": " .. tostring(message))
        end
    end
    if default ~= nil and opts.transport == default:given_transport() then
        default:set_error_handler(opts.on_error)
        return
    end
    local previous = default
    default = client.new(opts)
    if previous ~= nil then
        previous:close()
    end
end

---Run `fn` in a coroutine where each call without a callback waits for its
---result, and raises a failure that stops the coroutine. `on_error`, else
---the default client's handler, receives that failure once.
---@param fn function
---@param on_error? fun(err: any, traceback: string)
---@return shoal.Task
function shoal.async(fn, on_error)
    return async.run(fn, function(err, traceback)
        if on_error == nil then
            return current():report(err, traceback)
        end
        current():protected(on_error, err, traceback)
    end)
end

---`pcall` that lets `fn` wait for calls inside `shoal.async`, which Lua 5.1's
---own `pcall` does not.
shoal.pcall = async.pcall

---Call `handler` for each event `name` on the default client.
---@see shoal.Client.on
function shoal.on(name, opts, handler)
    return current().on(name, opts, handler)
end

---Each subject's functions, which call the default client's.
local probe = client.new({})
for _, subject in ipairs(client.subjects()) do
    local delegates = {}
    for name in pairs(probe[subject]) do
        delegates[name] = function(...)
            return current()[subject][name](...)
        end
    end
    shoal[subject] = delegates
end
shoal.selectors.parse = selectors.parse
shoal.selectors.format = selectors.format
shoal.events = events.names()

return setmetatable(shoal, {
    __index = function(_, name)
        local modules = host.get().modules
        return modules and modules[name]
    end,
})
