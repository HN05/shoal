---Named events for automation, such as `thread.changed`, built on a
---client's shared subscriptions. A handler receives the record's value
---and its key: `handler(thread, key)`. A removal passes the last value
---known, if any.
local constants = require("shoal.generated.constants")
local errors = require("shoal.errors")
local subscriptions = require("shoal.subscriptions")

---The topic that brings each kind of record.
local TOPICS = {
    repository = "repositories",
    space = "spaces",
    link = "links",
    sessions = "sessions",
    thread = "threads",
    approval = "approvals",
    alert = "alerts",
}

---The supported events, each with the kind of record it concerns and
---what happens to the record: `changed` as it appears or changes,
---`removed`, or `requested` only as it appears.
local NAMES = { ["approval.requested"] = { kind = "approval", action = "requested" } }
for _, name in pairs(constants.events) do
    local kind, action = string.match(name, "^([%w_]+)%.(%a+)$")
    if TOPICS[kind] ~= nil then
        NAMES[name] = { kind = kind, action = action }
    end
end

local events = { topics = TOPICS }

---Each supported event's name, sorted.
function events.names()
    local names = {}
    for name in pairs(NAMES) do
        names[#names + 1] = name
    end
    table.sort(names)
    return names
end

local function equal(a, b)
    if a == b then
        return true
    end
    if type(a) ~= "table" or type(b) ~= "table" then
        return false
    end
    for key, value in pairs(a) do
        if not equal(value, b[key]) then
            return false
        end
    end
    for key in pairs(b) do
        if a[key] == nil then
            return false
        end
    end
    return true
end

---A listener that calls `handler` for the event `spec` describes,
---through `client`, which reports what the handler raises.
local function listener(spec, initial, handler, client)
    local function fire(record)
        client:protected(handler, record.record, record.key)
    end
    local function appeared(record)
        if record.kind == spec.kind and spec.action ~= "removed" then
            fire(record)
        end
    end
    local self = {}
    function self:joined(records)
        if initial then
            for _, record in ipairs(subscriptions.sorted(records)) do
                appeared(record)
            end
        end
    end
    function self:snapshot(_, previous, records)
        if previous == nil then
            return self:joined(records)
        end
        for _, record in ipairs(subscriptions.sorted(records)) do
            local before = previous[subscriptions.key(record.key)]
            if before == nil then
                appeared(record)
            elseif spec.action == "changed" and record.kind == spec.kind and not equal(before, record) then
                fire(record)
            end
        end
        if spec.action == "removed" then
            for key, before in pairs(previous) do
                if records[key] == nil and before.kind == spec.kind then
                    fire(before)
                end
            end
        end
    end
    function self:changed(update, before)
        local record = update.record
        if record.kind ~= spec.kind then
            return
        end
        if spec.action == "changed" or (spec.action == "requested" and before == nil) then
            fire(record)
        end
    end
    function self:removed(update, before)
        if update.key.kind == spec.kind and spec.action == "removed" then
            client:protected(handler, before and before.record, update.key)
        end
    end
    function self:failed(err)
        client:report(err)
    end
    return self
end

local function invalid(message)
    error(errors.new(errors.INVALID_ARGUMENT, message), 3)
end

---Give `client` its `on`.
---@param client shoal.Client
function events.install(client)
    local named = {}

    ---Call `handler` for each event `name`, such as `thread.changed`, from
    ---now on. With `initial`, call it once for each matching record that
    ---exists already. A registration with the `id` of an earlier one
    ---replaces it.
    ---@param name string
    ---@param opts? {initial?: boolean, id?: string}
    ---@param handler fun(value: any, key: shoal.RecordKey)
    ---@return shoal.Handle
    function client.on(name, opts, handler)
        if handler == nil and type(opts) == "function" then
            opts, handler = nil, opts
        end
        opts = opts or {}
        local spec = NAMES[name]
        if spec == nil then
            invalid("shoal.on has no event " .. tostring(name) .. "; it has " .. table.concat(events.names(), ", "))
        end
        for key in pairs(opts) do
            if key ~= "initial" and key ~= "id" then
                invalid("shoal.on has no option " .. tostring(key))
            end
        end
        if type(handler) ~= "function" then
            invalid("shoal.on needs a handler")
        end
        local id = opts.id
        if id ~= nil and named[id] ~= nil then
            named[id]:close()
        end
        local handle = client.hub:listen({ TOPICS[spec.kind] }, listener(spec, opts.initial == true, handler, client))
        if id ~= nil then
            named[id] = handle
        end
        return handle
    end
end

return events
