-- A typo that only shows when the line runs: `gmae` instead of `game`.
local Main = {}

function Main:start()
    self.wall = game.object("wall 1")
end

local function move(wall)
    local position = gmae.pose(wall).position
    game.place(wall, position + vector.create(0, 0, 0.1))
end

function Main:tick()
    move(self.wall)
end

return Main
