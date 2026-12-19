---A client's shared subscriptions. Listeners of the same topics share one
---subscription of the transport, and the hub keeps its records by key, so
---a listener that joins later starts from them and a snapshot after a
---reconnect is compared with them.
local errors = require("shoal.errors")

---@class shoal.Handle
---@field private release fun()
local Handle = {}
Handle.__index = Handle

---Stop delivering to this listener. The shared subscription ends with its
---last listener.
function Handle:close()
    local release = self.release
    if release ~= nil then
        self.release = nil
        release()
    end
end

---A listener of a shared subscription, told of each update with the hub's
---records: `joined(records)` for those before it joined, then
---`snapshot(update, previous, records)`, `changed(update, before)`,
---`removed(update, before)`, and once `failed(err)`.
---@class shoal.Listener

---@class shoal.Hub
---@field private client shoal.Client
---@field private shared table<string, table>
local Hub = {}
Hub.__index = Hub

local subscriptions = {}

---The string a record key compares by.
---@param key shoal.RecordKey
function subscriptions.key(key)
    return key.kind .. "/" .. key.id
end

---`records`, a table by key, as a list in the order of their keys.
function subscriptions.sorted(records)
    local keys = {}
    for key in pairs(records) do
        keys[#keys + 1] = key
    end
    table.sort(keys)
    local list = {}
    for i, key in ipairs(keys) do
        list[i] = records[key]
    end
    return list
end

local function name_of(topics)
    local seen, sorted = {}, {}
    for _, topic in ipairs(topics) do
        if not seen[topic] then
            seen[topic] = true
            sorted[#sorted + 1] = topic
        end
    end
    table.sort(sorted)
    return table.concat(sorted, ","), sorted
end

local function copy(list)
    local result = {}
    for i, item in ipairs(list) do
        result[i] = item
    end
    return result
end

---@param client shoal.Client
---@return shoal.Hub
function subscriptions.hub(client)
    return setmetatable({ client = client, shared = {} }, Hub)
end

---Tell `listener` of the updates of `topics` until the handle closes.
---@param topics string[]
---@param listener shoal.Listener
---@return shoal.Handle
function Hub:listen(topics, listener)
    local handle = setmetatable({}, Handle)
    local name, sorted = name_of(topics)
    local shared = self.shared[name]
    if shared == nil then
        shared = { name = name, listeners = { listener } }
        self.shared[name] = shared
        handle.release = function()
            self:leave(shared, listener)
        end
        local subscription = self.client:subscribe(sorted, function(err, update)
            self:update(shared, err, update)
        end)
        shared.subscription = subscription
        if shared.released then
            subscription:close()
        end
        return handle
    end
    local joined = { listener = listener, closed = false }
    handle.release = function()
        joined.closed = true
        self:leave(shared, listener)
    end
    self.client:deliver(function()
        if joined.closed then
            return
        end
        if self.shared[name] ~= shared then
            handle.release = self:listen(topics, listener).release
            return
        end
        shared.listeners[#shared.listeners + 1] = listener
        if shared.records ~= nil then
            listener:joined(shared.records)
        end
    end)
    return handle
end

function Hub:leave(shared, listener)
    for i, each in ipairs(shared.listeners) do
        if each == listener then
            table.remove(shared.listeners, i)
            break
        end
    end
    if #shared.listeners > 0 or self.shared[shared.name] ~= shared then
        return
    end
    self.shared[shared.name] = nil
    shared.released = true
    if shared.subscription ~= nil then
        shared.subscription:close()
    end
end

function Hub:update(shared, err, update)
    if self.shared[shared.name] ~= shared then
        return
    end
    if err == nil and update.kind == "ended" then
        err = errors.new(update.failure.code, update.message, update.failure.details)
    end
    local listeners = copy(shared.listeners)
    local client = self.client
    if err ~= nil then
        self.shared[shared.name] = nil
        for _, listener in ipairs(listeners) do
            client:protected(listener.failed, listener, err)
        end
        return
    end
    local records = shared.records
    if update.kind == "snapshot" then
        local replaced = {}
        for _, record in ipairs(update.records) do
            replaced[subscriptions.key(record.key)] = record
        end
        shared.records = replaced
        for _, listener in ipairs(listeners) do
            client:protected(listener.snapshot, listener, update, records, replaced)
        end
    elseif update.kind == "changed" then
        local key = subscriptions.key(update.record.key)
        local before = records and records[key]
        if records ~= nil then
            records[key] = update.record
        end
        for _, listener in ipairs(listeners) do
            client:protected(listener.changed, listener, update, before)
        end
    elseif update.kind == "removed" then
        local key = subscriptions.key(update.key)
        local before = records and records[key]
        if records ~= nil then
            records[key] = nil
        end
        for _, listener in ipairs(listeners) do
            client:protected(listener.removed, listener, update, before)
        end
    end
end

---End every shared subscription, telling no listener.
function Hub:close()
    local shared = self.shared
    self.shared = {}
    for _, each in pairs(shared) do
        each.released = true
        if each.subscription ~= nil then
            each.subscription:close()
        end
    end
end

---A listener that passes each update to `callback(err, event)` as it
---came, and the records before it joined as a snapshot.
local function raw(callback)
    local listener = {}
    function listener:joined(records)
        callback(nil, { kind = "snapshot", records = subscriptions.sorted(records), resynced = false })
    end
    function listener:snapshot(update)
        callback(nil, update)
    end
    function listener:changed(update)
        callback(nil, update)
    end
    function listener:removed(update)
        callback(nil, update)
    end
    function listener:failed(err)
        callback(err, nil)
    end
    return listener
end

local function invalid(message)
    error(errors.new(errors.INVALID_ARGUMENT, message), 3)
end

---Give `client` its `subscriptions.subscribe`.
---@param client shoal.Client
function subscriptions.install(client)
    client.subscriptions = {
        ---Follow the records of `opts.topics`: `callback(err, event)`
        ---receives a snapshot first, then each change and removal, and a
        ---later snapshot that replaces what came before. A failure ends it.
        ---@param opts {topics: shoal.Topic[]}
        ---@param callback fun(err: shoal.Error?, event: shoal.Update?)
        ---@return shoal.Handle
        subscribe = function(opts, callback)
            if type(opts) ~= "table" or type(opts.topics) ~= "table" or #opts.topics == 0 then
                invalid("shoal.subscriptions.subscribe needs { topics = { ... } }")
            end
            for key in pairs(opts) do
                if key ~= "topics" then
                    invalid("shoal.subscriptions.subscribe has no option " .. tostring(key))
                end
            end
            if type(callback) ~= "function" then
                invalid("shoal.subscriptions.subscribe needs a callback")
            end
            return client.hub:listen(opts.topics, raw(callback))
        end,
    }
end

return subscriptions
