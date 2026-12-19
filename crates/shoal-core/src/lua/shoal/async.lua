---Coroutines that wait for callback-style operations. Lua 5.1 cannot
---yield across `pcall`, so `async.pcall` protects a call inside a task.
local errors = require("shoal.errors")

local unpack = table.unpack or unpack

---A host may leave out the debug library, and with it tracebacks.
local traceback_of = debug and debug.traceback

local function traceback(co, message)
    return traceback_of and traceback_of(co, message)
end

local async = {}

---The task each coroutine runs for, a protected call's included.
local tasks = setmetatable({}, { __mode = "k" })

---What a task yields to wait for an operation.
local AWAIT = {}

---@class shoal.Task
---@field private failed fun(err: any, traceback: string)
---@field private pending? shoal.Request
---@field private waiting? table
---@field private cancelled? boolean
local Task = {}
Task.__index = Task

---Cancel the operation the task waits for, which then fails in the task
---with the code `cancelled`, as does every later one.
function Task:cancel()
    self.cancelled = true
    local pending = self.pending
    if pending ~= nil then
        pending:cancel()
    end
end

local function pack(...)
    return { n = select("#", ...), ... }
end

local step

---Wait for what `start` begins in `task`'s coroutine `co`, then go on.
local function wait(task, co, start)
    local token = {}
    task.waiting = token
    local pending = start(function(err, result)
        if task.waiting ~= token then
            return
        end
        task.waiting = nil
        task.pending = nil
        step(task, co, err, result)
    end)
    if task.waiting == token then
        task.pending = pending
    end
end

step = function(task, co, ...)
    local ok, tag, start = coroutine.resume(co, ...)
    if not ok then
        return task.failed(tag, traceback(co, tostring(tag)))
    end
    if coroutine.status(co) == "dead" then
        return
    end
    if tag ~= AWAIT then
        local err = errors.new(errors.INVALID_ARGUMENT, "a shoal.async function yielded outside a Shoal operation")
        return task.failed(err, traceback(co, err.message))
    end
    wait(task, co, start)
end

---Run `fn` in a new task now. `failed` receives a failure the task does
---not handle, once. An operation calls `done` on the host's event loop,
---where the task goes on.
---@param fn function
---@param failed fun(err: any, traceback: string)
---@return shoal.Task
function async.run(fn, failed)
    local task = setmetatable({}, Task)
    task.failed = function(err, traceback)
        if task.cancelled and errors.is(err) and err.code == errors.CANCELLED then
            return
        end
        failed(err, traceback)
    end
    local co = coroutine.create(fn)
    tasks[co] = task
    step(task, co)
    return task
end

---Whether the running coroutine is a task's.
function async.running()
    local co = coroutine.running()
    return co ~= nil and tasks[co] ~= nil
end

---Begin an operation with `start(done)` and wait for `done(err, result)`:
---the result, else raise the failure.
---@param start fun(done: fun(err: any, result: any)): shoal.Request?
function async.await(start)
    local task = tasks[coroutine.running()]
    if task.cancelled then
        error(errors.new(errors.CANCELLED, "the task was cancelled"), 0)
    end
    local err, result = coroutine.yield(AWAIT, start)
    if err ~= nil then
        error(err, 0)
    end
    return result
end

---`pcall` that lets `fn` wait for operations inside a task.
function async.pcall(fn, ...)
    local task = tasks[coroutine.running()]
    if task == nil then
        return pcall(fn, ...)
    end
    local child = coroutine.create(fn)
    tasks[child] = task
    local results = pack(coroutine.resume(child, ...))
    while true do
        if not results[1] then
            return false, results[2]
        end
        if coroutine.status(child) == "dead" then
            return unpack(results, 1, results.n)
        end
        results = pack(coroutine.resume(child, coroutine.yield(unpack(results, 2, results.n))))
    end
end

return async
