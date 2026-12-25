-- Goal: drive the orange crate and push the wooden ones into the green light, all of them
-- before the time is up.
--
-- Change a number here and save this file while the game runs: it changes at once.

local TIME = 60    -- seconds that you have
local SPEED = 8    -- how fast you drive, in metres a second
local TURN = 130   -- how fast you turn, in degrees a second
local KICK = 0     -- a push forward (try 2000) for a wooden crate when you touch it

local Main = {}

-- The level stands at its beginning. This also runs after every restart.
function Main:start()
    local state = self.state
    state.me = game.object("model 1")
    state.goal = game.zone("goal")
    assert(state.me, "the level has no object 'model 1' to drive")
    assert(state.goal, "the level has no zone 'goal'")

    state.left = 0
    for _, object in game.objects() do
        if object ~= state.me and game.is_movable(object) then
            state.left += 1
        end
    end

    state.clock = game.start_timer(TIME, "time up")
    game.follow(state.me)
    local place = game.pose(state.goal)
    game.start_emitter("light", vector.create(place.x, 0.2, place.z), 60)
end

-- The middle of something that moves came into a zone.
function Main:zone_entered(zone, object)
    local state = self.state
    if zone ~= state.goal or object == state.me or state.over then
        return
    end
    local place = game.pose(object)
    game.emit("light", place)
    game.play_at(game.sound("part_clank.wav"), place)
    game.remove(object)
    state.left -= 1
    if state.left == 0 then
        self:win()
    end
end

function Main:win()
    local state = self.state
    state.over = "You won!"
    state.seconds = game.time()
    game.stop_timer(state.clock)
    local best = game.saved("best")
    if not best or state.seconds < best then
        game.save("best", state.seconds)
        state.record = true
    end
end

-- A timer is done; the name is the one that `start_timer` was given.
function Main:timer(name)
    if name == "time up" then
        self.state.over = "The time is up"
    end
end

-- Two things began to touch.
function Main:contact_began(first, second)
    local me = self.state.me
    if first ~= me and second ~= me then
        return
    end
    local crate = if first == me then second else first
    if crate and KICK > 0 and game.is_movable(crate) then
        local from, to = game.pose(me), game.pose(crate)
        local away = vector.create(to.x - from.x, 0, to.z - from.z)
        game.apply_impulse(crate, vector.normalize(away) * KICK)
        game.play_at(game.sound("impact_light.wav"), to)
    end
end

-- Pushes the orange crate so that it soon has the speed and the turn that are wanted.
-- `gas` and `turn` go from -1 to 1.
local function drive(me, gas, turn)
    local place, rotation = game.pose(me)
    local speed, spin = game.velocity(me)
    local yaw = math.rad(rotation.x)
    local ahead = vector.create(math.cos(yaw), 0, -math.sin(yaw))
    local left = vector.create(-math.sin(yaw), 0, -math.cos(yaw))

    local missing = ahead * (gas * SPEED) - speed
    game.apply_impulse(me, vector.create(missing.x, 0, missing.z) * 15)

    -- A push to one side in front and one to the other side behind turn it.
    local push = left * ((turn * math.rad(TURN) - spin.y) * 14)
    game.apply_impulse_at(me, push, place + ahead / 2)
    game.apply_impulse_at(me, -push, place - ahead / 2)
end

-- Once in every step, 60 times a second.
function Main:tick()
    if game.pressed("restart") then
        game.restart_level()
    end
    if self.state.over then
        drive(self.state.me, 0, 0)
    else
        drive(self.state.me, game.axis("back", "forward"), game.axis("right", "left"))
    end
end

-- What is on the screen. It can ask the game things but not change it.
function Main:ui()
    local state = self.state
    ui.panel("top", function()
        ui.title(`Crates left: {state.left}`)
        local seconds = if state.over then state.seconds or 0 else game.time_left(state.clock)
        ui.text(`Time: {string.format("%.1f", seconds)} s`)
    end)
    ui.panel("top_left", function()
        ui.text("W A S D or arrows: drive")
        ui.text("R: again    Esc: pause")
    end)
    if state.over then
        ui.panel("centre", function()
            ui.title(state.over)
            if state.record then
                ui.text("That is your best time so far")
            end
            local best = game.saved("best")
            if best then
                ui.text(`Best time: {string.format("%.1f", best)} s`)
            end
            ui.button("restart", "Again")
        end)
    end
end

return Main
