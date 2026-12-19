---A client: the generated methods bound to one transport, each a request
---through a callback or inside `shoal.async`, with the client's shared
---subscriptions, selector resolution and actions.
local actions = require("shoal.actions")
local async = require("shoal.async")
local errors = require("shoal.errors")
local events = require("shoal.events")
local generated = require("shoal.generated.methods")
local host = require("shoal.host")
local selectors = require("shoal.selectors")
local subscriptions = require("shoal.subscriptions")

local unpack = table.unpack or unpack

---A host may leave out the debug library, and with it tracebacks.
local traceback_of = debug and debug.traceback

---What a client sends requests and subscriptions through. A host's
---adapter keeps its I/O and process lifecycle; see `docs/reference/apps.md`.
---@class shoal.Transport
---@field request fun(self: shoal.Transport, method: string, params: table, callback: fun(err: table?, result: any)): {cancel: fun(self: table)}
---@field subscribe fun(self: shoal.Transport, topics: string[], callback: fun(err: table?, update: shoal.Update?)): {close: fun(self: table)}
---@field close fun(self: shoal.Transport)

---A request in flight.
---@class shoal.Request
---@field private complete fun(err: shoal.Error?, result: any)
---@field private sent? {cancel: fun(self: table)}
---@field private done boolean
local Request = {}
Request.__index = Request

---Ask the server to cancel the request. The callback still runs once: with
---the outcome, or with a failure of code `cancelled` once the server
---confirms the cancellation.
function Request:cancel()
    if self.done then
        return
    end
    local sent = self.sent
    if type(sent) ~= "table" or type(sent.cancel) ~= "function" then
        error(errors.new(errors.UNSUPPORTED, "this client's transport cannot cancel requests"), 2)
    end
    sent:cancel()
end

---@class shoal.Client
---@field private given? shoal.Transport
---@field private used? shoal.Transport
---@field private on_error? fun(err: any, traceback: string?)
---@field private pending table<shoal.Request, true>
---@field private closed boolean
---@field private hub shoal.Hub
local Client = {}
Client.__index = Client

local function pack(...)
    return { n = select("#", ...), ... }
end

---Call `fn` with the arguments, reporting what it raises.
function Client:protected(fn, ...)
    local args = pack(...)
    local traceback
    local ok, err = xpcall(function()
        return fn(unpack(args, 1, args.n))
    end, function(raised)
        traceback = traceback_of and traceback_of(tostring(raised), 2)
        return raised
    end)
    if not ok then
        self:report(err, traceback)
    end
end

---Run `fn` with the arguments on the host's event loop, reporting what
---it raises.
function Client:deliver(fn, ...)
    local args = pack(...)
    host.schedule(function()
        self:protected(fn, unpack(args, 1, args.n))
    end)
end

---Show a failure that no callback or handler took: through the client's
---`on_error`, else the host's `report`, else raise it.
function Client:report(err, traceback)
    local handler = self.on_error or host.get().report
    if handler == nil then
        error(err, 0)
    end
    handler(err, traceback)
end

---The client's transport, created from the host's default on first use.
---@return shoal.Transport?, shoal.Error?
function Client:transport()
    if self.used == nil then
        local create = host.get().transport
        if create == nil then
            local message = "no transport: pass one to shoal.setup or shoal.new, or load Shoal in a host that supplies one"
            return nil, errors.new(errors.UNSUPPORTED, message)
        end
        self.used = create()
    end
    return self.used
end

---Send `method` with `params` and call `callback` once with `(err, result)`.
---@return shoal.Request
function Client:send(method, params, decode, callback)
    local request = setmetatable({ done = false }, Request)
    request.complete = function(err, result)
        if request.done then
            return
        end
        request.done = true
        self.pending[request] = nil
        self:deliver(callback, err, result)
    end
    if self.closed then
        request.complete(errors.new(errors.CLOSED, "the client is closed"))
        return request
    end
    local transport, failure = self:transport()
    if transport == nil then
        request.complete(failure)
        return request
    end
    self.pending[request] = true
    request.sent = transport:request(method, params, function(err, result)
        if errors.is(err) then
            return request.complete(err)
        end
        local decoded, value = decode(err, result)
        if decoded ~= nil then
            decoded = errors.decoded(decoded)
        end
        request.complete(decoded, value)
    end)
    return request
end

---Run `start(done)`, which calls `done(err, result)` once: through
---`callback`, else inside a task, where the result returns.
function Client:operation(name, callback, start)
    if callback ~= nil then
        return start(callback)
    end
    if not async.running() then
        local message = name .. " needs a callback outside a coroutine that shoal.async runs"
        error(errors.new(errors.NEEDS_CALLBACK, message), 3)
    end
    return async.await(start)
end

---The generated methods' request function.
function Client:request(method, params, decode, callback)
    params = selectors.encode(params)
    return self:operation(method, callback, function(done)
        return self:send(method, params, decode, done)
    end)
end

---Follow `topics` through the transport: `on_update(err, update)` for
---each update until the returned subscription closes.
function Client:subscribe(topics, on_update)
    local closed = false
    local inert = {
        close = function()
            closed = true
        end,
    }
    local function updated(err, update)
        if closed or self.closed then
            return
        end
        if err ~= nil then
            err = errors.from_transport(err)
        end
        self:deliver(on_update, err, update)
    end
    local transport, failure = self:transport()
    if transport == nil then
        updated(failure)
        return inert
    end
    if type(transport.subscribe) ~= "function" then
        updated(errors.new(errors.UNSUPPORTED, "this client's transport cannot subscribe"))
        return inert
    end
    local sent = transport:subscribe(topics, updated)
    return {
        close = function()
            closed = true
            sent:close()
        end,
    }
end

---Release the client's requests, subscriptions and transport. Requests in
---flight fail with the code `closed`; nothing later reaches a callback.
function Client:close()
    if self.closed then
        return
    end
    self.closed = true
    self.hub:close()
    local pending = self.pending
    self.pending = {}
    for request in pairs(pending) do
        request.complete(errors.new(errors.CLOSED, "the client was closed"))
    end
    if self.used ~= nil then
        self.used:close()
    end
end

---The transport the client was given, if any, rather than the host's.
function Client:given_transport()
    return self.given
end

---Replace the client's error handler.
function Client:set_error_handler(on_error)
    self.on_error = on_error
end

local client = {}

---The subjects the library adds to the generated ones.
local ADDED = { "subscriptions", "selectors", "inbox" }

---The name of each table of functions a client has, such as `spaces`.
---@return string[]
function client.subjects()
    local names = {}
    for name, value in pairs(generated({ request = function() end })) do
        if type(value) == "table" and name ~= "subscriptions" then
            names[#names + 1] = name
        end
    end
    for _, name in ipairs(ADDED) do
        names[#names + 1] = name
    end
    table.sort(names)
    return names
end

---A client that sends through `options.transport`, else the host's
---default, which it creates on first use.
---@param options {transport?: shoal.Transport, on_error?: fun(err: any, traceback: string?)}
---@return shoal.Client
function client.new(options)
    local self = setmetatable({
        given = options.transport,
        used = options.transport,
        on_error = options.on_error,
        pending = {},
        closed = false,
    }, Client)
    self.hub = subscriptions.hub(self)
    local api = generated({
        request = function(...)
            return self:request(...)
        end,
    })
    api.initialize = nil
    api.subscriptions = nil
    for name, value in pairs(api) do
        self[name] = value
    end
    subscriptions.install(self)
    events.install(self)
    selectors.install(self)
    actions.install(self)
    return self
end

return client
