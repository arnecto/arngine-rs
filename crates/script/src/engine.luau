-- The engine's own part of a script's world. It runs once, before the libraries are locked.
-- `lent` holds at 1 the function that reaches the engine, while a script is lent one.
local lent, write = ...

local error, select, tostring, concat, create = error, select, tostring, table.concat, table.create

local own = {}

-- The function that a script has for the engine's function number `row`. An error of it is an
-- ordinary error of Lua: a text that begins with the line of the script.
function own.reach(row, name)
    local closed = name .. " works only in a handler that the engine calls, not while a file is loaded"
    return function(...)
        local call = lent[1]
        if call == nil then
            error(closed, 2)
        end
        local done, value = call(row, ...)
        if not done then
            error(value, 2)
        end
        return value
    end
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
