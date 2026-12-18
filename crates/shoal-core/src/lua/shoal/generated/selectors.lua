-- Generated from shoal-selectors by `shoal run generate`.
---The rules of single-entity selectors, and the parser that reads them.
local rules = {
    space = { prefix = "s", max = "4294967295" },
    machine = { prefix = "m", max = "4294967295" },
    repository = { prefix = "r", max = "4294967295" },
    alert = { prefix = "a", max = "18446744073709551615" },
    issue = { prefix = "i", max = "18446744073709551615", owner = "repository", owner_max = "4294967295", relative = true },
    pr = { prefix = "pr", max = "18446744073709551615", owner = "repository", owner_max = "4294967295", relative = true },
    ci = { prefix = "ci", max = "18446744073709551615", owner = "repository", owner_max = "4294967295", relative = true },
    thread = { prefix = "t", max = "4294967295", owner = "space", owner_max = "4294967295", relative = true },
    approval = { prefix = "ap", max = "4294967295", owner = "space", owner_max = "4294967295", relative = true },
    post = { prefix = "post", max = "4294967295", within = { "thread", "issue", "pr" } },
    review = { prefix = "review", max = "4294967295", within = { "pr", "space" }, relative = true },
}

local U64_MAX = "18446744073709551615"

local by_prefix = {}
for kind, rule in pairs(rules) do
    by_prefix[rule.prefix] = kind
end

---Whether `digits`, without leading zeros, exceeds `max`.
local function exceeds(digits, max)
    if #digits ~= #max then
        return #digits > #max
    end
    return digits > max
end

---The letters and the number of one part of a selector, such as `s` and
---`12` of `s012`, or nil.
local function part(text)
    local letters, digits = string.match(text, "^(%a*)(%d+)$")
    if letters == nil then
        return nil
    end
    digits = (string.gsub(digits, "^0+", ""))
    if digits == "" then
        digits = "0"
    end
    return letters, digits
end

local function contains(list, value)
    for _, each in ipairs(list) do
        if each == value then
            return true
        end
    end
    return false
end

---@class shoal.SelectorRef
---@field kind string
---@field number string The number as exact decimal digits.
---@field owner? string The selector of what it belongs to, such as `s12` of `s12/t3`.

---A reference's selector, such as `s12/t3`.
---@param ref shoal.SelectorRef
---@return string
local function format(ref)
    local text = rules[ref.kind].prefix .. ref.number
    if ref.owner ~= nil then
        return ref.owner .. "/" .. text
    end
    return text
end

---Read one entity's selector, such as `s12/t3`, checking its syntax only:
---the reference, or nil and why the text names no entity.
---@param text string
---@return shoal.SelectorRef?, string?
local function parse(text)
    if type(text) ~= "string" then
        return nil, "malformed"
    end
    local owner_text, item = string.match(text, "^(.*)/([^/]*)$")
    if owner_text == nil then
        item = text
    end
    local letters, digits = part(item)
    if letters == nil then
        return nil, "malformed"
    end
    if exceeds(digits, U64_MAX) then
        return nil, "too_large"
    end
    if letters == "" then
        return nil, "no_kind"
    end
    local kind = by_prefix[letters]
    if kind == nil then
        return nil, "prefix"
    end
    local rule = rules[kind]
    if rule.within ~= nil then
        if exceeds(digits, rule.max) then
            return nil, "too_large"
        end
        if owner_text == nil then
            if rule.relative then
                return { kind = kind, number = digits }
            end
            return nil, "within"
        end
        local owner, refusal = parse(owner_text)
        if owner == nil then
            return nil, refusal
        end
        if not contains(rule.within, owner.kind) then
            return nil, "within"
        end
        return { kind = kind, number = digits, owner = format(owner) }
    end
    if owner_text ~= nil and string.find(owner_text, "/", 1, true) then
        return nil, "chain"
    end
    local owner
    if owner_text ~= nil then
        local owner_letters, owner_digits = part(owner_text)
        if owner_letters == nil then
            return nil, "malformed"
        end
        if exceeds(owner_digits, U64_MAX) then
            return nil, "too_large"
        end
        if owner_letters ~= "" and by_prefix[owner_letters] == nil then
            return nil, "prefix"
        end
        if rule.owner == nil or by_prefix[owner_letters] ~= rule.owner then
            return nil, "owner"
        end
        if exceeds(owner_digits, rule.owner_max) then
            return nil, "too_large"
        end
        owner = rules[rule.owner].prefix .. owner_digits
    end
    if exceeds(digits, rule.max) then
        return nil, "too_large"
    end
    return { kind = kind, number = digits, owner = owner }
end

return {
    rules = rules,
    parse = parse,
    format = format,
}
