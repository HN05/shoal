-- A transport that records each request and subscription for a test to
-- answer, and a host whose scheduled functions run when the test says.
local fake = {}

---A transport whose `requests` and `subscriptions` the test answers with
---`reply`, `fail` and `update`.
function fake.transport()
    local transport = { requests = {}, subscriptions = {}, cancelled = {}, closed = false }

    function transport:request(method, params, callback)
        local request = { method = method, params = params, callback = callback }
        self.requests[#self.requests + 1] = request
        return {
            cancel = function()
                self.cancelled[#self.cancelled + 1] = request
            end,
        }
    end

    function transport:subscribe(topics, callback)
        local subscription = { topics = topics, callback = callback, closed = false }
        self.subscriptions[#self.subscriptions + 1] = subscription
        return {
            close = function()
                subscription.closed = true
            end,
        }
    end

    function transport:close()
        self.closed = true
    end

    ---The latest request of `method`.
    function transport:last(method)
        for i = #self.requests, 1, -1 do
            if self.requests[i].method == method then
                return self.requests[i]
            end
        end
        error("no request of " .. method)
    end

    function transport:reply(method, result)
        self:last(method).callback(nil, result)
    end

    function transport:fail(method, code, message, details)
        local data = { code = code, details = details }
        self:last(method).callback({ code = 1, message = message or code, data = data })
    end

    ---Deliver `update` to each open subscription.
    function transport:update(update)
        for _, subscription in ipairs(self.subscriptions) do
            if not subscription.closed then
                subscription.callback(nil, update)
            end
        end
    end

    function transport:open_subscriptions()
        local open = 0
        for _, subscription in ipairs(self.subscriptions) do
            if not subscription.closed then
                open = open + 1
            end
        end
        return open
    end

    return transport
end

---A host whose `schedule` queues functions until `run`, and whose
---`report` records each failure.
function fake.host(fields)
    local host = { queue = {}, reported = {} }
    local definition = {
        schedule = function(fn)
            host.queue[#host.queue + 1] = fn
        end,
        report = function(err)
            host.reported[#host.reported + 1] = err
        end,
    }
    for key, value in pairs(fields or {}) do
        definition[key] = value
    end
    function host.run()
        while #host.queue > 0 do
            table.remove(host.queue, 1)()
        end
    end
    require("shoal.host").set(definition)
    return host
end

---A thread record of a subscription, with its key.
function fake.thread(id, name)
    return { key = { kind = "thread", id = id }, kind = "thread", record = { id = id, name = name, selector = "s1/t" .. id } }
end

function fake.approval(id)
    return { key = { kind = "approval", id = id }, kind = "approval", record = { key = id } }
end

function fake.snapshot(records, resynced)
    return { kind = "snapshot", records = records, resynced = resynced or false }
end

return fake
