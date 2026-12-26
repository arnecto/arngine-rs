-- A soldier who goes in a circle and shoots. When his magazine is empty he puts a new one in
-- while he goes on; it is full when the clip `reload` is over.
-- For a project of your own, copy the two models from `assets/models` of the engine into
-- `assets/models` of the project.
local SOLDIER = "models/soldier_rigged.glb"
local RIFLE = "models/rifle_parts.glb"
local ROUNDS = 3
-- The metres a second at which the feet of the clips do not slide, and how many rounds of
-- steps a second they make.
local WALK, WALK_ROUNDS = 1.2, 1
local RUN, RUN_ROUNDS = 3.2, 1.5

local Main = {}

local function between(a, b, share)
    return a + (b - a) * share
end

-- Lets him go with as much of `run` in `walk` as this speed needs.
local function go(me, yaw, speed)
    local run = math.clamp((speed - WALK) / (RUN - WALK), 0, 1)
    local metres = between(WALK / WALK_ROUNDS, RUN / RUN_ROUNDS, run)
    local natural = metres * between(WALK_ROUNDS, RUN_ROUNDS, run)
    game.turn(me, yaw)
    game.walk(me, game.direction(yaw, 0) * speed)
    game.play_animation(me, "walk", true, speed / natural, nil, nil, "run", run)
end

function Main:start()
    local state = self.state
    state.me = game.spawn_character(vector.create(0, 0, 3), 0, SOLDIER)
    state.rounds = ROUNDS
    game.attach(state.me, "weapon", RIFLE, "rifle")
    game.attach(state.me, "magazine", RIFLE, "magazine")
    game.play_animation(state.me, "aim", true, 1, 0, "spine")
    game.start_timer(0.5, "shot")
    game.follow(state.me)
end

function Main:timer(name)
    local state = self.state
    game.start_timer(0.5, "shot")
    if state.rounds > 0 then
        state.rounds -= 1
        game.add_animation(state.me, "shoot", false, 1, 0.05, "spine")
        -- 0.6 m from the hand along the barrel.
        local hand, rotation = game.bone_pose(state.me, "weapon")
        game.emit("sparks", hand + game.direction(rotation.x, rotation.y) * 0.6)
    elseif game.animation(state.me, "upper") ~= "reload" then
        game.play_animation(state.me, "reload", false, 1, 0.15, "spine")
    end
end

function Main:animation_done(object, layer)
    if object == self.state.me and layer == "upper" then
        self.state.rounds = ROUNDS
        game.play_animation(object, "aim", true, 1, 0.15, "spine")
    end
end

function Main:tick()
    -- Faster and slower again, between walking and running.
    local speed = 2.2 - math.cos(game.time())
    go(self.state.me, game.time() * 40, speed)
end

function Main:ui()
    local clip, time, length = game.animation(self.state.me, "upper")
    ui.panel("top", function()
        ui.title(`{self.state.rounds} rounds`)
        ui.text(clip or "nothing")
        ui.bar(if clip then time / length else 0)
    end)
end

return Main
