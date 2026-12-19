---What the application that loads the library supplies: its default
---transport, scheduling, error reporting, native UI and its own options
---and modules. An application registers itself before user code
---requires `shoal`; without one, every capability is absent.
local errors = require("shoal.errors")

---@class shoal.Host
---@field transport? fun(): shoal.Transport A new transport for a client that names none.
---@field schedule? fun(fn: function) Run `fn` soon on the host's event loop, where callbacks may call the host's API.
---@field report? fun(err: any, traceback?: string) Show a failure no handler took.
---@field ui? shoal.Ui
---@field options? table<string, fun(value: any): boolean, string?> Validate and apply the `shoal.setup` option of each name.
---@field modules? table<string, table> Extra modules, such as `editor`, under `shoal`.

---@class shoal.Ui
---@field select? fun(items: any[], opts: {prompt: string, format: fun(item: any): string}, on_choice: fun(item: any?))
---@field attach? fun(space: string, done: fun(err: shoal.Error?))
---@field open_thread? fun(thread: string, done: fun(err: shoal.Error?))
---@field open_inbox? fun(listing: shoal.Listing, done: fun(err: shoal.Error?))

local FIELDS = { transport = "function", schedule = "function", report = "function", ui = "table", options = "table", modules = "table" }

local function immediately(fn)
    fn()
end

local current = {}

local host = {}

---Register the application that hosts the library, replacing any other.
---@param definition shoal.Host
function host.set(definition)
    for key, value in pairs(definition) do
        local expected = FIELDS[key]
        if expected == nil then
            error(errors.new(errors.INVALID_ARGUMENT, "a host has no field " .. tostring(key)), 2)
        end
        if type(value) ~= expected then
            error(errors.new(errors.INVALID_ARGUMENT, "a host's " .. key .. " must be a " .. expected), 2)
        end
    end
    local library = require("shoal")
    for name in pairs(definition.modules or {}) do
        if rawget(library, name) ~= nil then
            error(errors.new(errors.INVALID_ARGUMENT, "the host's module " .. name .. " takes a name the library holds"), 2)
        end
    end
    current = definition
end

---@return shoal.Host
function host.get()
    return current
end

---Run `fn` on the host's event loop.
function host.schedule(fn)
    return (current.schedule or immediately)(fn)
end

return host
