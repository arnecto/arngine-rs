-- The engine's own part of a script's world. It runs once, before the libraries are locked.
-- `lent` holds at 1 the function that reaches the engine, while a script is lent one, and at 2
-- the one that finds other files, while a script is loaded.
local lent, write = ...

local error, pcall, select, tostring, type, typeof = error, pcall, select, tostring, type, typeof
local concat, create = table.concat, table.create

local own = {}

local function closed(name)
    return name .. " works only in a handler that the engine calls, not while a file is loaded"
end

-- The results of the engine, or its error as an ordinary one of Lua: a text that begins with
-- the line of the script. `level` counts from here to the script.
local function pass(level, done, ...)
    if not done then
        error((...), level)
    end
    return ...
end

-- The function that a script has for the engine's function number `row`.
function own.reach(row, name)
    local closed = closed(name)
    return function(...)
        local call = lent[1]
        if call == nil then
            error(closed, 2)
        end
        return pass(3, call(row, ...))
    end
end

-- One that takes a function, which runs between the calls number `row` and the next.
function own.enclose(row, name)
    local closed = closed(name)
    return function(about, content)
        local call = lent[1]
        if call == nil then
            error(closed, 2)
        end
        if type(content) ~= "function" then
            error(name .. ": its second argument must be a function, not " .. typeof(content), 2)
        end
        pass(3, call(row, about))
        local done, why = pcall(content)
        -- Also after an error, which the script may catch.
        call(row + 1)
        if not done then
            error(why, 0)
        end
    end
end

-- What a script gets for a name that `library` does not have.
function own.missing(library)
    return function(_, name)
        error("there is no " .. library .. "." .. tostring(name), 2)
    end
end

-- What the files that were required have returned, and those that have not returned yet.
local returned, begun = {}, {}

function own.require(name)
    if type(name) ~= "string" then
        error("require: the name of a file has to be a text, not " .. typeof(name), 2)
    end
    local value = returned[name]
    if value ~= nil then
        return value
    end
    local find = lent[2]
    if find == nil then
        error("require works only while a file is loaded: write it at the top of the file", 2)
    end
    if begun[name] then
        error("require: " .. name .. " needs itself, by what it requires, or has failed before", 2)
    end
    local run = pass(3, find(name))
    begun[name] = true
    value = run()
    if value == nil then
        error("require: " .. name .. " has to return something, for example a table", 2)
    end
    returned[name] = value
    return value
end

function own.print(...)
    local count = select("#", ...)
    local texts = create(count)
    for index = 1, count do
        texts[index] = tostring((select(index, ...)))
    end
    write(concat(texts, " "))
end

return own
