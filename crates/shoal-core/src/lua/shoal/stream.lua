---A transport over a `shoal rpc` session that the host's adapter connects
---to, such as a child process's pipes. The adapter keeps the I/O and the
---process; this module frames JSON-RPC messages with `Content-Length`
---headers, initializes each connection before other requests, and
---subscribes again after a reconnect.
local constants = require("shoal.generated.constants")
local errors = require("shoal.errors")

local UPDATE = "shoal/subscriptions/update"

---@class shoal.StreamAdapter
---@field connect fun(on_data: fun(bytes: string), on_closed: fun(reason: string?)): shoal.Link?, string? Open a session; nil and why where it cannot.
---@field encode fun(value: table): string JSON, with an empty table as an object.
---@field decode fun(text: string): table JSON, with no field for a null.
---@field client? string The name `shoal/initialize` gives the session.

---@class shoal.Link
---@field write fun(bytes: string)
---@field close fun()

---@class shoal.Stream: shoal.Transport
---@field private adapter shoal.StreamAdapter
---@field private connection? table
---@field private last integer
---@field private subscriptions table[]
---@field private closed boolean
local Stream = {}
Stream.__index = Stream

---A request's entry: `message` without its ID, and `done(err, result)`.
---Queued until the connection is initialized, then pending by its ID.

local function finish(entry, err, result)
    if entry.finished then
        return
    end
    entry.finished = true
    entry.done(err, result)
end

function Stream:write(connection, message)
    message.jsonrpc = "2.0"
    local body = self.adapter.encode(message)
    connection.link.write("Content-Length: " .. #body .. "\r\n\r\n" .. body)
end

function Stream:send(connection, entry)
    self.last = self.last + 1
    entry.id = self.last
    connection.pending[entry.id] = entry
    self:write(connection, { id = entry.id, method = entry.method, params = entry.params })
end

---Send `entry` once `connection` is initialized.
function Stream:enqueue(connection, entry)
    if connection.ready then
        self:send(connection, entry)
    else
        connection.queued[#connection.queued + 1] = entry
    end
end

function Stream:initialized(connection, err)
    local queued = connection.queued
    connection.queued = {}
    if err ~= nil then
        local failure = errors.from_transport(err)
        local live = {}
        for i, subscription in ipairs(self.subscriptions) do
            live[i] = subscription
        end
        for _, subscription in ipairs(live) do
            self:lose(subscription, failure)
        end
        self:drop(connection)
        for _, entry in ipairs(queued) do
            finish(entry, failure)
        end
        return
    end
    connection.ready = true
    for _, entry in ipairs(queued) do
        self:send(connection, entry)
    end
end

---The open connection, connecting and initializing first if none is.
---@return table?, shoal.Error?
function Stream:connect()
    if self.closed then
        return nil, errors.new(errors.CLOSED, "the transport is closed")
    end
    if self.connection ~= nil then
        return self.connection
    end
    local connection = { buffer = "", queued = {}, pending = {}, subscriptions = {}, ready = false }
    self.connection = connection
    local link, reason = self.adapter.connect(function(bytes)
        self:received(connection, bytes)
    end, function(why)
        self:disconnected(connection, why)
    end)
    if link == nil then
        self.connection = nil
        return nil, errors.new(errors.DISCONNECTED, "no shoal rpc session: " .. tostring(reason))
    end
    connection.link = link
    local initialize = {
        method = "shoal/initialize",
        params = { protocol = constants.PROTOCOL, client = self.adapter.client or "shoal.lua" },
        done = function(err)
            self:initialized(connection, err)
        end,
    }
    self:send(connection, initialize)
    return connection
end

---@class shoal.Sent
local Sent = {}
Sent.__index = Sent

---Ask the session to cancel the request: `$/cancelRequest` once it went
---out, which the session answers with the outcome or the cancellation.
function Sent:cancel()
    local entry, connection = self.entry, self.connection
    if entry.finished then
        return
    end
    if entry.id == nil then
        for i, queued in ipairs(connection.queued) do
            if queued == entry then
                table.remove(connection.queued, i)
                break
            end
        end
        return finish(entry, errors.new(errors.CANCELLED, "the request was cancelled before it was sent"))
    end
    if self.stream.connection == connection then
        self.stream:write(connection, { method = "$/cancelRequest", params = { id = entry.id } })
    end
end

function Stream:request(method, params, callback)
    local entry = { method = method, params = params, done = callback }
    local connection, failure = self:connect()
    if connection == nil then
        finish(entry, failure)
    else
        self:enqueue(connection, entry)
    end
    return setmetatable({ stream = self, entry = entry, connection = connection }, Sent)
end

---Subscribe `subscription` on the open connection.
function Stream:start(subscription)
    local connection, failure = self:connect()
    if connection == nil then
        return self:lose(subscription, failure)
    end
    local entry = {
        method = "shoal/subscriptions/subscribe",
        params = { topics = subscription.topics },
        subscription = subscription,
    }
    entry.done = function(err, result)
        if err ~= nil then
            return self:lose(subscription, errors.from_transport(err))
        end
        if subscription.closed then
            return self:unsubscribe(connection, result.subscription)
        end
        subscription.id = result.subscription
        connection.subscriptions[result.subscription] = subscription
    end
    self:enqueue(connection, entry)
end

---End `subscription` with `failure`.
function Stream:lose(subscription, failure)
    self:forget(subscription)
    if not subscription.closed then
        subscription.closed = true
        subscription.callback(failure)
    end
end

function Stream:forget(subscription)
    for i, each in ipairs(self.subscriptions) do
        if each == subscription then
            table.remove(self.subscriptions, i)
            return
        end
    end
end

function Stream:unsubscribe(connection, id)
    connection.subscriptions[id] = nil
    if self.connection == connection then
        local entry = { method = "shoal/subscriptions/unsubscribe", params = { subscription = id }, done = function() end }
        self:enqueue(connection, entry)
    end
end

function Stream:subscribe(topics, callback)
    local subscription = { topics = topics, callback = callback, closed = false }
    self.subscriptions[#self.subscriptions + 1] = subscription
    self:start(subscription)
    return {
        close = function()
            if subscription.closed then
                return
            end
            subscription.closed = true
            self:forget(subscription)
            local connection = self.connection
            if subscription.id ~= nil and connection ~= nil and connection.subscriptions[subscription.id] == subscription then
                self:unsubscribe(connection, subscription.id)
            end
        end,
    }
end

function Stream:dispatch(connection, message)
    if message.method == UPDATE then
        local params = message.params
        local subscription = connection.subscriptions[params.subscription]
        if subscription == nil or subscription.closed then
            return
        end
        if params.update.kind == "ended" then
            connection.subscriptions[params.subscription] = nil
            subscription.closed = true
            self:forget(subscription)
        end
        return subscription.callback(nil, params.update)
    end
    if message.method ~= nil or message.id == nil then
        return
    end
    local entry = connection.pending[message.id]
    if entry == nil then
        return
    end
    connection.pending[message.id] = nil
    finish(entry, message.error, message.result)
end

---Read the messages `bytes` completes.
function Stream:received(connection, bytes)
    if self.connection ~= connection then
        return
    end
    connection.buffer = connection.buffer .. bytes
    while true do
        local buffer = connection.buffer
        local ends = string.find(buffer, "\r\n\r\n", 1, true)
        if ends == nil then
            return
        end
        local length = tonumber(string.match(string.lower(string.sub(buffer, 1, ends)), "content%-length:%s*(%d+)"))
        if length == nil then
            return self:drop(connection, "a message without its Content-Length")
        end
        local first = ends + 4
        if #buffer < first + length - 1 then
            return
        end
        connection.buffer = string.sub(buffer, first + length)
        local ok, message = pcall(self.adapter.decode, string.sub(buffer, first, first + length - 1))
        if not ok or type(message) ~= "table" then
            return self:drop(connection, "a message that is not JSON")
        end
        self:dispatch(connection, message)
        if self.connection ~= connection then
            return
        end
    end
end

---Close `connection` and fail what waits on it, as when it ended.
function Stream:drop(connection, reason)
    if self.connection == connection then
        connection.link.close()
        self:disconnected(connection, reason)
    end
end

---Fail the requests `connection` carried. After an initialized connection,
---connect again and subscribe each live subscription again, which brings
---a snapshot that replaces what came before.
function Stream:disconnected(connection, reason)
    if self.connection ~= connection then
        return
    end
    self.connection = nil
    local failure = errors.new(errors.DISCONNECTED, "the shoal rpc session ended: " .. tostring(reason or "closed"))
    local waiting = {}
    for _, entry in pairs(connection.pending) do
        waiting[#waiting + 1] = entry
    end
    for _, entry in ipairs(connection.queued) do
        waiting[#waiting + 1] = entry
    end
    table.sort(waiting, function(a, b)
        return (a.id or math.huge) < (b.id or math.huge)
    end)
    for _, entry in ipairs(waiting) do
        if entry.subscription == nil then
            finish(entry, failure)
        end
    end
    local live = {}
    for i, subscription in ipairs(self.subscriptions) do
        subscription.id = nil
        live[i] = subscription
    end
    for _, subscription in ipairs(live) do
        if connection.ready then
            self:start(subscription)
        else
            self:lose(subscription, failure)
        end
    end
end

---Close the connection and end every request and subscription.
function Stream:close()
    if self.closed then
        return
    end
    self.closed = true
    for _, subscription in ipairs(self.subscriptions) do
        subscription.closed = true
    end
    self.subscriptions = {}
    local connection = self.connection
    if connection ~= nil then
        connection.link.close()
        self:disconnected(connection, "the transport closed")
    end
end

local stream = {}

---A transport over the sessions `adapter` connects to, which connects on
---its first request.
---@param adapter shoal.StreamAdapter
---@return shoal.Stream
function stream.new(adapter)
    return setmetatable({ adapter = adapter, last = 0, subscriptions = {}, closed = false }, Stream)
end

return stream
