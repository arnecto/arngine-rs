-- First person: look around with the mouse, move with W A S D, push what you aim at.
--
-- Change a number here and save this file while the game runs: it changes at once.

local SPEED = 5         -- how fast you move, in metres a second
local FAST = 3          -- so many times faster with Shift
local SENSITIVITY = 3   -- 6 turns twice as far for the same movement of the mouse
local FOV = 70          -- how much you see from the bottom to the top, in degrees
local EYES = 1.7        -- how high your eyes are at the start, in metres
local PUSH = 1500       -- how hard you push a crate
local REACH = 60        -- how far you can push, in metres

local UP = vector.create(0, 1, 0)

local Main = {}

-- Puts the camera where the eyes are.
local function show(state)
    local ahead = game.direction(state.yaw, state.pitch)
    game.set_camera(state.eye, state.eye + ahead, FOV)
end

-- The level stands at its beginning. This also runs after every restart.
function Main:start()
    local state = self.state
    state.eye = vector.create(-8, EYES, 0)
    state.yaw, state.pitch = 0, 0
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

-- Nothing is in your way yet: you go through walls.
local function move(state)
    local ahead = game.direction(state.yaw, 0)
    local right = vector.cross(ahead, UP)
    local way = ahead * game.axis("back", "forward")
        + right * game.axis("left", "right")
        + UP * game.axis("sink", "rise")
    if way == vector.zero then
        return
    end
    local speed = if game.down("fast") then SPEED * FAST else SPEED
    -- There are 60 steps in a second.
    local eye = state.eye + vector.normalize(way) * (speed / 60)
    state.eye = vector.create(eye.x, math.max(eye.y, 0.3), eye.z)
end

-- What is in the middle of the picture, and what the buttons do with it.
local function aim(state)
    local ahead = game.direction(state.yaw, state.pitch)
    local point, out, distance, object = game.ray(state.eye, ahead, REACH)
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

-- Once in every step, 60 times a second.
function Main:tick()
    if game.pressed("restart") then
        game.restart_level()
    end
    local state = self.state
    look(state)
    move(state)
    aim(state)
    show(state)
end

-- What is on the screen. It can ask the game things but not change it.
function Main:ui()
    local state = self.state
    ui.panel("top_left", function()
        ui.text("Mouse: look    W A S D: move")
        ui.text("Space, Ctrl: up and down    Shift: fast")
        ui.text("Left button: push    Right button: a new crate")
        ui.text("R: again    Esc: pause, and the mouse is yours")
    end)
    ui.panel("top_right", function()
        ui.text(`Pushed: {state.pushed}`)
    end)
    if state.aimed then
        ui.panel("top", function() ui.text(state.aimed) end)
    end
end

return Main
