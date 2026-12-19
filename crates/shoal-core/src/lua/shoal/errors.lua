---Structured failures: those a request returns and those the library
---raises itself, each with a `code`, a `message` and optional `details`.
local constants = require("shoal.generated.constants")

local REQUEST_CANCELLED = -32800

---The JSON-RPC error code of a Shoal failure.
local FAILURE = 1

local Error = {}
Error.__index = Error
Error.__tostring = function(err)
    if err.code ~= nil then
        return err.code .. ": " .. tostring(err.message)
    end
    return tostring(err.message)
end

local errors = {
    ---The library's own failure codes, beside the server's in `server`.
    CANCELLED = "cancelled",
    CLOSED = "closed",
    DISCONNECTED = "disconnected",
    INVALID_ARGUMENT = "invalid_argument",
    NEEDS_CALLBACK = "needs_callback",
    NOT_ONE = "not_one",
    UNSUPPORTED = "unsupported",
    server = constants.errors,
}

---@param code string
---@param message string
---@param details? table
---@return shoal.Error
function errors.new(code, message, details)
    return setmetatable({ code = code, message = message, details = details }, Error)
end

---Whether `value` is a structured failure.
function errors.is(value)
    return getmetatable(value) == Error
end

---`err`, a failure the generated bindings decoded, as a structured one. A
---request the server confirms it cancelled has the code `cancelled`.
---@param err shoal.Error
---@return shoal.Error
function errors.decoded(err)
    if err.code == nil and err.rpc_code == REQUEST_CANCELLED then
        err.code = errors.CANCELLED
    end
    return setmetatable(err, Error)
end

---A transport's failure as a structured one: a JSON-RPC error object,
---whose `data` carries the Shoal failure, or a structured failure.
---@param err table
---@return shoal.Error
function errors.from_transport(err)
    if errors.is(err) then
        return err
    end
    local data = err.data
    if type(data) ~= "table" or err.code ~= FAILURE then
        data = {}
    end
    return errors.decoded({ code = data.code, message = err.message, details = data.details, rpc_code = err.code })
end

return errors
