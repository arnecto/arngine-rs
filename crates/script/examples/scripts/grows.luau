-- A table that grows for ever.
local Main = {}

function Main:start()
    self.list = {}
end

function Main:tick()
    while true do
        table.insert(self.list, "one more")
    end
end

return Main
