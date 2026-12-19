---Selector references, which parse without a connection, and the
---collection that resolving selectors gives.
local errors = require("shoal.errors")
local generated = require("shoal.generated.selectors")

---@class shoal.SelectorRef
local Ref = {}
Ref.__index = Ref
Ref.__tostring = generated.format

---What a set of selectors names: one page of `members`, the `total`
---across pages, the selector after which the `next` page starts, and the
---sources that listed only their newest members in `partial`.
---@class shoal.Collection: shoal.Members
local Collection = {}
Collection.__index = Collection

local selectors = { rules = generated.rules }

---Read one entity's selector, such as `s12/t3`, checking its syntax only:
---its reference, or nil and why it names no entity, such as `prefix`.
---@param text string
---@return shoal.SelectorRef?, string?
function selectors.parse(text)
    local ref, refusal = generated.parse(text)
    if ref == nil then
        return nil, refusal
    end
    return setmetatable(ref, Ref)
end

---@param ref shoal.SelectorRef
---@return string
function selectors.format(ref)
    return generated.format(ref)
end

---`value` with each reference in it as its selector, copying only the
---tables that change.
function selectors.encode(value)
    if type(value) ~= "table" then
        return value
    end
    if getmetatable(value) == Ref then
        return generated.format(value)
    end
    local copy
    for key, item in pairs(value) do
        local encoded = selectors.encode(item)
        if encoded ~= item then
            if copy == nil then
                copy = {}
                for k, v in pairs(value) do
                    copy[k] = v
                end
            end
            copy[key] = encoded
        end
    end
    return copy or value
end

---A single selector, as a string or a reference, rather than a list.
function selectors.is_single(value)
    return type(value) == "string" or getmetatable(value) == Ref
end

---@param members shoal.Members
---@return shoal.Collection
function selectors.collection(members)
    return setmetatable(members, Collection)
end

local function not_one(collection, message)
    local details = { total = collection.total, partial = collection.partial }
    error(errors.new(errors.NOT_ONE, message, details), 0)
end

---The only member, else raise a failure with the code `not_one`: the
---selectors name none or several across all pages, or a source listed
---only its newest members.
---@return shoal.Resolved
function Collection:one()
    if self.partial ~= nil and #self.partial > 0 then
        not_one(self, "the selectors name too many entities to list them all: " .. table.concat(self.partial, ", "))
    end
    if self.total ~= 1 then
        not_one(self, "the selectors name " .. tostring(self.total) .. " entities, not one")
    end
    if #self.members ~= 1 then
        not_one(self, "the selectors name one entity, but this page lacks it")
    end
    return self.members[1]
end

local RESOLVE_OPTIONS = { space = true, after = true, limit = true }

---Give `client` its `selectors`, whose `resolve` reads what selectors name.
---@param client shoal.Client
function selectors.install(client)
    local function resolve_one(target, opts, done)
        return client.spaces.resolve(target, { space = opts.space }, function(err, resolved)
            if err ~= nil then
                return done(err)
            end
            done(nil, selectors.collection({ members = { resolved }, total = 1 }))
        end)
    end

    local function resolve_set(targets, opts, done)
        local page = { space = opts.space, after = opts.after, limit = opts.limit }
        return client.spaces.resolve_set(targets, page, function(err, members)
            if err ~= nil then
                return done(err)
            end
            done(nil, selectors.collection(members))
        end)
    end

    client.selectors = {
        parse = selectors.parse,
        format = selectors.format,
        ---Resolve a selector, its reference, or a list of selectors such as
        ---`s12/t:open`, to the collection of what they name that the caller
        ---reads. A selector without an owner, such as `t3`, belongs to
        ---`opts.space`, else to the caller's space. `opts.after` and
        ---`opts.limit` page a set.
        ---@param targets string|shoal.SelectorRef|(string|shoal.SelectorRef)[]
        ---@param opts? {space?: string|shoal.SelectorRef, after?: string, limit?: integer}
        ---@param callback? fun(err: shoal.Error?, collection: shoal.Collection?)
        ---@return shoal.Collection|shoal.Request?
        resolve = function(targets, opts, callback)
            if callback == nil and type(opts) == "function" then
                opts, callback = nil, opts
            end
            opts = opts or {}
            for key in pairs(opts) do
                if not RESOLVE_OPTIONS[key] then
                    error(errors.new(errors.INVALID_ARGUMENT, "shoal.selectors.resolve has no option " .. tostring(key)), 2)
                end
            end
            return client:operation("shoal.selectors.resolve", callback, function(done)
                if selectors.is_single(targets) and selectors.parse(selectors.encode(targets)) ~= nil then
                    return resolve_one(targets, opts, done)
                end
                if selectors.is_single(targets) then
                    targets = { targets }
                end
                return resolve_set(targets, opts, done)
            end)
        end,
    }
end

return selectors
