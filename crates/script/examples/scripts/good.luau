-- A script without a mistake: it moves a wall through the level.
local Main = {}

function Main:start()
    self.wall = game.object("wall 1")
    self.steps = 0
    print("the level has", #game.objects(), "objects")
end

function Main:tick()
    self.steps += 1
    local position = game.pose(self.wall).position + vector.create(0, 0, 0.1)
    game.place(self.wall, position)
    if self.steps % 60 == 0 then
        print(`after {self.steps} steps the wall is at z = {string.format("%.1f", position.z)}`)
    end
end

return Main
