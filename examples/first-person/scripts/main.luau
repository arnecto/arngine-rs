-- First person: look around with the mouse, walk and jump, push what you aim at.
--
-- Change a number here and save this file while the game runs: it changes at once.

local SPEED = 4         -- how fast you walk, in metres a second
local FAST = 1.8        -- so many times faster with Shift
local JUMP = 1.1        -- how high you jump, in metres
local SENSITIVITY = 3   -- 6 turns twice as far for the same movement of the mouse
local FOV = 70          -- how much you see from the bottom to the top, in degrees
local HEIGHT = 1.8      -- how tall you are, in metres (from the next start on)
local EYES = 1.7        -- how high your eyes are above your feet
local PUSH = 1500       -- how hard you push a crate with the mouse
local REACH = 60        -- how far you can push, in metres
local LEVELS = { "yard", "arena" }  -- M goes from one to the next

local UP = vector.create(0, 1, 0)

local Main = {}

-- Puts the camera where the eyes are.
local function show(state)
    local ahead = game.direction(state.yaw, state.pitch)
    game.set_camera(state.eye, state.eye + ahead, FOV)
end

-- Where you begin, and which way you look: a map from Blender has a start point for it.
local function beginning()
    local start = game.zone("spawn_1")
    if start then
        local feet, rotation = game.pose(start)
        return feet, rotation.x
    end
    return vector.create(-8, 0, 0), 0
end

-- The level stands at its beginning. This also runs after every restart.
function Main:start()
    local state = self.state
    local feet, yaw = beginning()
    state.me = game.spawn_character(feet, yaw, nil, HEIGHT)
    state.eye = feet + UP * EYES
    state.yaw, state.pitch = yaw, 0
    state.pushed, state.made = 0, 0
    -- Esc, another window and the editor give the mouse back to you.
    game.capture_mouse(true)
    game.show_crosshair(true)
    show(state)
end

local function look(state)
    local right, up = game.look()
    -- A larger yaw turns to the left.
    state.yaw = (state.yaw - right * SENSITIVITY) % 360
    state.pitch = math.clamp(state.pitch + up * SENSITIVITY, -89, 89)
end

-- Tells the character where to go. Walls, steps, slopes and falling are the engine's.
local function move(state)
    local ahead = game.direction(state.yaw, 0)
    local right = vector.cross(ahead, UP)
    local way = ahead * game.axis("back", "forward") + right * game.axis("left", "right")
    if way ~= vector.zero then
        local speed = if game.down("fast") then SPEED * FAST else SPEED
        way = vector.normalize(way) * speed
    end
    game.walk(state.me, way)
    game.turn(state.me, state.yaw)
    if game.pressed("jump") then
        game.jump(state.me, JUMP)
    end
end

-- The eyes go with the feet, but up a step they go softly.
local function follow(state)
    local feet = game.pose(state.me)
    if feet.y < -20 then
        -- Over the edge of the world.
        game.restart_level()
    end
    local height = feet.y + EYES
    if game.on_ground(state.me) and math.abs(height - state.eye.y) < 0.6 then
        height = state.eye.y + (height - state.eye.y) * 0.3
    end
    state.eye = vector.create(feet.x, height, feet.z)
end

-- What is in the middle of the picture, and what the buttons do with it.
local function aim(state)
    local ahead = game.direction(state.yaw, state.pitch)
    -- The ray begins inside your own body, so that is left out.
    local point, out, distance, object = game.ray(state.eye, ahead, REACH, state.me)
    state.aimed = nil
    if not point then
        return
    end
    local name = if object then game.name(object) else "the ground"
    state.aimed = `{name}, {string.format("%.1f", distance)} m`

    if game.pressed("push") then
        game.emit("sparks", point, out)
        if object and game.apply_impulse_at(object, ahead * PUSH, point) then
            state.pushed += 1
        end
    end
    if game.pressed("crate") and state.made < 100 then
        game.spawn("models/crate.glb", point + out * 0.8, true)
        state.made += 1
    end
end

-- The level after this one. Only the arena has a start point.
local function next_level()
    game.change_level(if game.zone("spawn_1") then LEVELS[1] else LEVELS[2])
end

-- Once in every step, 60 times a second.
function Main:tick()
    if game.pressed("restart") then
        game.restart_level()
    elseif game.pressed("map") then
        next_level()
    end
    local state = self.state
    look(state)
    follow(state)
    move(state)
    aim(state)
    show(state)
end

-- What is on the screen. It can ask the game things but not change it.
function Main:ui()
    local state = self.state
    ui.panel("top_left", function()
        ui.text("Mouse: look    W A S D: walk    Shift: run")
        ui.text("Space: jump    M: the other level    R: again")
        ui.text("Left button: push    Right button: a new crate")
        ui.text("Esc: pause, and the mouse is yours")
    end)
    ui.panel("top_right", function()
        ui.text(`Pushed: {state.pushed}`)
    end)
    if state.aimed then
        ui.panel("top", function() ui.text(state.aimed) end)
    end
end

return Main
