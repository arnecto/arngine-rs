-- A loop without an end. `pcall` does not save it.
local Main = {}

function Main:tick()
    while true do
        pcall(function()
            while true do end
        end)
    end
end

return Main
