-- Shooter: hold the arena against the raiders.
--
-- Change a number here and save this file while the game runs: it changes at once.
-- Most numbers about the raiders also count for those who are there already.

-- You
local HEALTH = 100            -- the health you begin with
local SPEED = 4               -- how fast you walk, in metres a second
local FAST = 1.6              -- so many times faster with Shift
local JUMP = 1.1              -- how high you jump, in metres
local SENSITIVITY = 3         -- 6 turns twice as far for the same movement of the mouse
local FOV = 70                -- how much you see from the bottom to the top, in degrees

-- Your rifle
local MAGAZINE = 30           -- shots in one magazine
local FIRE_DELAY = 0.12       -- seconds between two shots while the button is held
local RELOAD_TIME = 1.6       -- seconds that a new magazine takes
local DAMAGE = 1              -- what a shot in the body, an arm or a leg takes from a raider
local HEAD_DAMAGE = 3         -- what a shot in the head takes

-- The raiders
local ENEMIES_TO_WIN = 10     -- shoot this many and you have won
local AT_ONCE = 3             -- the most that come at you at the same time
local SPAWN_DELAY = 2         -- seconds between two new raiders
local ENEMY_HEALTH = 3        -- so many body shots and a raider falls
local ENEMY_SPEED = 2.2       -- how fast they walk, in metres a second
local KEEP_DISTANCE = 4       -- so near they come when they see you, in metres
local SHOOT_RANGE = 22        -- so far they can shoot, in metres
local SHOOT_EVERY = 1.4       -- seconds between two of their shots (and before the first)
local ACCURACY = 0.55         -- how many of their shots hit: 1 is all of them
local SHOT_DAMAGE = 7         -- what a shot takes from your health
local HIT_REACH = 1.6         -- nearer than this they strike you instead
local STRIKE_EVERY = 1        -- seconds between two blows
local STRIKE_DAMAGE = 15      -- what a blow takes from your health
local GIVE_UP = 25            -- a raider who has not seen you for so many seconds starts again elsewhere
local CORPSE_TIME = 4         -- seconds that a fallen raider stays

-- Where raiders appear: names of start points of the map, or places (east, up, south).
local SPAWNS = { "spawn_2", vector.create(17, 0.1, 16), vector.create(8, 0.1, -17), vector.create(17, 0.1, 0), vector.create(0, 0.1, -17) }
local SPAWN_AWAY = 12         -- not nearer to you than this, in metres

local UP = vector.create(0, 1, 0)
local EYES = 1.7              -- how high your eyes are above your feet
local ENEMY_EYES = 1.6
local RANGE = 100             -- how far your rifle reaches
local SCORE_PER_RAIDER = 100

local RIFLE = "models/rifle.glb"
local RAIDER = "models/raider.glb"
local RAIDER_RIFLE = "models/raider_rifle.glb"

-- The raider as boxes, so that a shot hits what is seen, arms too. Each box is in the
-- raider's own measure: forward, up and to his right, from the middle between his feet.
local BOXES = {}
local function box(part, low_forward, high_forward, low_up, high_up, low_side, high_side)
    table.insert(BOXES, {
        part = part,
        low = vector.create(low_forward, low_up, low_side),
        high = vector.create(high_forward, high_up, high_side),
    })
end
box("head", -0.10, 0.20, 1.48, 1.82, -0.13, 0.13)
box("body", -0.28, 0.24, 0.85, 1.48, -0.26, 0.26)
for _, side in { -1, 1 } do
    local function beside(a, b)
        return math.min(a * side, b * side), math.max(a * side, b * side)
    end
    box("leg", -0.12, 0.18, 0.0, 0.85, beside(0.02, 0.26))
    box("arm", -0.14, 0.20, 1.10, 1.45, beside(0.26, 0.40))
    box("arm", -0.10, 0.22, 0.70, 1.10, beside(0.30, 0.50))
end

local Main = {}

local function steps(seconds)
    return math.max(1, math.round(seconds * 60))
end

local function flat(v)
    return vector.create(v.x, 0, v.z)
end

-- The yaw with which one looks along `way`.
local function yaw_of(way)
    return math.deg(math.atan2(-way.z, way.x))
end

local function sound(file, volume, pitch, at)
    game.play(game.sound(file), volume, pitch, at)
end

---------------------------------------------------------------------------------------------
-- Where the camera and the rifle are

local function view(state)
    local ahead = game.direction(state.yaw, state.pitch)
    game.set_camera(state.eye, state.eye + ahead, FOV)
    local right = vector.normalize(vector.cross(game.direction(state.yaw, 0), UP))
    local over = vector.cross(right, ahead)
    -- The rifle goes back with a shot and down while you reload.
    local down, tilt = 0.2, state.pitch
    if state.reload > 0 then
        down, tilt = 0.34, state.pitch - 30
    end
    local back = 0.42 - state.kick * 0.06
    local at = state.eye + ahead * back + right * 0.16 - over * down
    game.place(state.rifle, at, vector.create(state.yaw, tilt, 0))
end

local function beginning()
    local start = game.zone("spawn_1")
    if start then
        local feet, rotation = game.pose(start)
        return feet, rotation.x
    end
    return vector.create(-8, 0, 0), 0
end

function Main:start()
    local state = self.state
    local feet, yaw = beginning()
    state.me = game.spawn_character(feet, yaw)
    state.eye = feet + UP * EYES
    state.yaw, state.pitch = yaw, 0
    state.health, state.ammo, state.score = HEALTH, MAGAZINE, 0
    state.reload, state.cooldown, state.kick = 0, 0, 0
    state.hurt, state.marker = 0, 0
    state.enemies, state.corpses = {}, {}
    state.sent, state.killed = 0, 0
    state.next_spawn = steps(1)
    state.over = nil
    state.rifle = game.spawn(RIFLE, state.eye, false)
    -- Only to be seen: your shots and your body go through it.
    game.set_solid(state.rifle, false)
    game.capture_mouse(true)
    game.show_crosshair(true)
    view(state)
end

local function finish(state, how)
    state.over = how
    game.capture_mouse(false)
    game.show_crosshair(false)
    game.walk(state.me, vector.zero)
    for _, enemy in state.enemies do
        game.walk(enemy.body, vector.zero)
    end
    sound("part_clank.wav", 1, if how == "won" then 1.6 else 0.6)
end

local function hurt(state, damage)
    if state.over then
        return
    end
    state.health = math.max(0, state.health - damage)
    state.hurt = steps(0.6)
    sound("glass_crack.wav", 0.5, 0.8)
    if state.health == 0 then
        finish(state, "lost")
    end
end

---------------------------------------------------------------------------------------------
-- The raiders

local function spawn_places()
    local places = {}
    for _, place in SPAWNS do
        if type(place) == "string" then
            local zone = game.zone(place)
            if zone then
                local at = game.pose(zone)
                table.insert(places, at + UP * 0.05)
            end
        else
            table.insert(places, place)
        end
    end
    return places
end

-- A place that is far enough from you and free; if there is none, the farthest.
local function spawn_place(state)
    local me = game.pose(state.me)
    local good, farthest, far = {}, nil, -1
    for _, place in spawn_places() do
        local distance = vector.magnitude(flat(place - me))
        local free = true
        for _, enemy in state.enemies do
            if vector.magnitude(flat(game.pose(enemy.body) - place)) < 1.5 then
                free = false
            end
        end
        if free and distance >= SPAWN_AWAY then
            table.insert(good, place)
        end
        if free and distance > far then
            farthest, far = place, distance
        end
    end
    if #good > 0 then
        return good[1 + math.floor(game.random() * #good)]
    end
    return farthest
end

local function fresh(enemy, at)
    enemy.last = at
    enemy.check, enemy.fails, enemy.detour, enemy.angle = 30, 0, 0, 0
    enemy.side = if game.random() < 0.5 then -1 else 1
    enemy.aim, enemy.strike, enemy.unseen, enemy.sees = 0, 0, 0, false
    enemy.moving = false
end

local function send_raider(state)
    local at = spawn_place(state)
    if not at then
        return
    end
    local yaw = yaw_of(game.pose(state.me) - at)
    state.sent += 1
    local enemy = {
        body = game.spawn_character(at, yaw, RAIDER),
        rifle = game.spawn(RAIDER_RIFLE, at + UP * 1.1, false),
        health = ENEMY_HEALTH,
        yaw = yaw,
        -- They look for you in different steps.
        look = state.sent % 6,
    }
    game.set_solid(enemy.rifle, false)
    fresh(enemy, at)
    table.insert(state.enemies, enemy)
end

local function raider_shoots(state, enemy, from, to)
    local way = vector.normalize(to - from)
    local muzzle = from + way * 0.8 - UP * 0.3
    sound("impact_heavy.wav", 0.6, 1.3, muzzle)
    game.emit("sparks", muzzle, way, nil, 5, 0.5, 0.6)
    if game.random() < ACCURACY then
        hurt(state, SHOT_DAMAGE)
    end
end

local function drive(state, enemy)
    local feet = game.pose(enemy.body)
    local me = game.pose(state.me)
    local to = flat(me - feet)
    local distance = vector.magnitude(to)
    local eye = feet + UP * ENEMY_EYES

    enemy.look = (enemy.look + 1) % 6
    if enemy.look == 0 then
        local line = state.eye - eye
        local _, _, _, object = game.ray(eye, line, vector.magnitude(line) + 1, enemy.body)
        enemy.sees = object == state.me
    end
    enemy.unseen = if enemy.sees then 0 else enemy.unseen + 1

    -- Shoot or strike.
    enemy.strike = math.max(0, enemy.strike - 1)
    if distance < HIT_REACH and math.abs(me.y - feet.y) < 1.5 and enemy.sees then
        if enemy.strike == 0 then
            enemy.strike = steps(STRIKE_EVERY)
            sound("impact_light.wav", 0.8, 0.8, eye)
            hurt(state, STRIKE_DAMAGE)
        end
    elseif enemy.sees and distance <= SHOOT_RANGE then
        enemy.aim += 1
        if enemy.aim >= steps(SHOOT_EVERY) then
            enemy.aim = 0
            raider_shoots(state, enemy, eye, state.eye)
        end
    else
        enemy.aim = 0
    end

    -- Walk towards you; if something is in the way, try a side for a while.
    local stay = enemy.sees and distance <= math.max(KEEP_DISTANCE, 0.9)
    local way = vector.zero
    if not stay and distance > 0.9 then
        way = vector.normalize(to)
        if enemy.detour > 0 then
            way = game.direction(yaw_of(way) + enemy.angle, 0)
        end
    end
    enemy.detour = math.max(0, enemy.detour - 1)
    enemy.check -= 1
    if enemy.check <= 0 then
        local went = vector.magnitude(flat(feet - enemy.last))
        if enemy.moving and went < ENEMY_SPEED * 0.2 then
            enemy.fails += 1
            -- The same side a few times, then the other one.
            if enemy.fails % 4 == 0 then
                enemy.side = -enemy.side
            end
            enemy.angle = enemy.side * (60 + game.random() * 70)
            enemy.detour = steps(0.6 + game.random() * 1.4)
        elseif enemy.detour == 0 then
            enemy.fails = 0
        end
        enemy.check, enemy.last = 30, feet
    end
    enemy.moving = way ~= vector.zero
    game.walk(enemy.body, way * ENEMY_SPEED)

    if enemy.sees then
        enemy.yaw = yaw_of(to)
    elseif way ~= vector.zero then
        enemy.yaw = yaw_of(way)
    end
    game.turn(enemy.body, enemy.yaw)

    -- Lost for good: once more from another place.
    if enemy.unseen > steps(GIVE_UP) then
        local at = spawn_place(state)
        if at then
            game.place(enemy.body, at)
            fresh(enemy, at)
            feet = at
        end
    end

    local ahead = game.direction(enemy.yaw, 0)
    local right = vector.cross(ahead, UP)
    local hands = feet + UP * 1.15 + ahead * 0.28 + right * 0.14
    game.place(enemy.rifle, hands, vector.create(enemy.yaw, 0, 0))
end

local function fall(state, index)
    local enemy = table.remove(state.enemies, index)
    local feet = game.pose(enemy.body)
    game.remove(enemy.body)
    game.remove(enemy.rifle)
    -- A loose figure in his place, leaning back, so that it tips over.
    local corpse = game.spawn(RAIDER, feet + UP * 0.12, true, 1, "box", vector.create(enemy.yaw, 22, 0))
    table.insert(state.corpses, { object = corpse, left = steps(CORPSE_TIME) })
    state.killed += 1
    state.score += SCORE_PER_RAIDER
    sound("impact_heavy.wav", 0.7, 0.7, feet)
    if state.killed >= ENEMIES_TO_WIN then
        finish(state, "won")
    end
end

local function raiders(state)
    for index = #state.corpses, 1, -1 do
        local corpse = state.corpses[index]
        corpse.left -= 1
        if corpse.left <= 0 then
            game.remove(corpse.object)
            table.remove(state.corpses, index)
        end
    end
    if state.over then
        return
    end
    state.next_spawn -= 1
    if state.next_spawn <= 0 and #state.enemies < AT_ONCE and state.sent < ENEMIES_TO_WIN then
        send_raider(state)
        state.next_spawn = steps(SPAWN_DELAY)
    end
    for _, enemy in state.enemies do
        drive(state, enemy)
    end
end

---------------------------------------------------------------------------------------------
-- Your shots

-- How far along the ray the box is, or nothing. All in the raider's own measure.
local function enters(from, way, b)
    local near, far = 0, math.huge
    for _, axis in { "x", "y", "z" } do
        local start, step = from[axis], way[axis]
        if math.abs(step) < 1e-6 then
            if start < b.low[axis] or start > b.high[axis] then
                return nil
            end
        else
            local first = (b.low[axis] - start) / step
            local second = (b.high[axis] - start) / step
            near = math.max(near, math.min(first, second))
            far = math.min(far, math.max(first, second))
        end
    end
    return if near <= far then near else nil
end

-- The raider that the ray hits first, how far, and where on him.
local function raider_hit(state, from, way)
    local best, best_distance, best_part = nil, RANGE, nil
    for index, enemy in state.enemies do
        local ahead = game.direction(enemy.yaw, 0)
        local right = vector.cross(ahead, UP)
        local off = from - game.pose(enemy.body)
        local at = vector.create(vector.dot(off, ahead), off.y, vector.dot(off, right))
        local along = vector.create(vector.dot(way, ahead), way.y, vector.dot(way, right))
        for _, b in BOXES do
            local distance = enters(at, along, b)
            if distance and distance < best_distance then
                best, best_distance, best_part = index, distance, b.part
            end
        end
    end
    return best, best_distance, best_part
end

-- What of the level is in the way of a shot. The bodies of the raiders are left out: whether
-- one is hit is a matter of the boxes above.
local function wall_hit(state, from, way)
    local ignore, gone = state.me, 0
    for _ = 1, 8 do
        local point, out, distance, object = game.ray(from, way, RANGE, ignore)
        if not point then
            break
        end
        local raider = false
        for _, enemy in state.enemies do
            raider = raider or object == enemy.body
        end
        if not raider then
            return gone + distance, point, out, object
        end
        gone += distance
        from, ignore = point, object
    end
    return RANGE
end

local function shoot(state)
    state.ammo -= 1
    state.cooldown = steps(FIRE_DELAY)
    state.kick = 1
    local way = game.direction(state.yaw, state.pitch)
    local right = vector.normalize(vector.cross(game.direction(state.yaw, 0), UP))
    local muzzle = state.eye + way * 1.0 + right * 0.13 - UP * 0.14
    game.emit("sparks", muzzle, way, nil, 4, 0.4, 0.5)
    sound("impact_heavy.wav", 0.45, 1.8)

    local wall, point, out, object = wall_hit(state, state.eye, way)
    local index, distance, part = raider_hit(state, state.eye, way)
    if index and distance < wall then
        local enemy = state.enemies[index]
        local where = state.eye + way * distance
        game.emit("dust", where, -way, nil, 8, 1, 0.6)
        sound("impact_light.wav", 0.9, 1.4)
        state.marker = steps(0.2)
        enemy.health -= if part == "head" then HEAD_DAMAGE else DAMAGE
        -- Who is shot at knows where from.
        enemy.sees, enemy.unseen = true, 0
        if enemy.health <= 0 then
            fall(state, index)
        end
    elseif point then
        game.emit("sparks", point, out, nil, 8)
        if object then
            game.apply_impulse_at(object, way * 40, point)
        end
    end
end

local function reload(state)
    if state.reload == 0 and state.ammo < MAGAZINE then
        state.reload = steps(RELOAD_TIME)
        sound("part_clank.wav", 0.8, 1)
    end
end

local function rifle(state)
    state.cooldown = math.max(0, state.cooldown - 1)
    state.kick = math.max(0, state.kick - 0.2)
    if state.reload > 0 then
        state.reload -= 1
        if state.reload == 0 then
            state.ammo = MAGAZINE
            sound("part_clank.wav", 0.8, 1.5)
        end
        return
    end
    if game.pressed("reload") then
        reload(state)
    elseif (game.down("fire") or game.pressed("fire")) and state.cooldown == 0 then
        if state.ammo > 0 then
            shoot(state)
        else
            reload(state)
        end
    end
end

---------------------------------------------------------------------------------------------
-- You

local function move(state)
    local right, up = game.look()
    state.yaw = (state.yaw - right * SENSITIVITY) % 360
    state.pitch = math.clamp(state.pitch + up * SENSITIVITY, -89, 89)

    local feet = game.pose(state.me)
    if feet.y < -20 then
        game.restart_level()
    end
    local height = feet.y + EYES
    -- Up a step the eyes go softly.
    if game.on_ground(state.me) and math.abs(height - state.eye.y) < 0.6 then
        height = state.eye.y + (height - state.eye.y) * 0.3
    end
    state.eye = vector.create(feet.x, height, feet.z)

    local ahead = game.direction(state.yaw, 0)
    local side = vector.cross(ahead, UP)
    local way = ahead * game.axis("back", "forward") + side * game.axis("left", "right")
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

function Main:tick()
    local state = self.state
    if state.over then
        if game.pressed("restart") then
            game.restart_level()
        end
        raiders(state)
        return
    end
    state.hurt = math.max(0, state.hurt - 1)
    state.marker = math.max(0, state.marker - 1)
    move(state)
    rifle(state)
    if not state.over then
        raiders(state)
    end
    view(state)
end

function Main:ui()
    local state = self.state
    ui.panel("top_left", function()
        ui.title(`Health: {state.health}`)
        ui.bar(state.health / HEALTH)
        ui.title(`Ammo: {state.ammo} / {MAGAZINE}`)
        if state.reload > 0 then
            ui.text("Reloading...")
        elseif state.ammo == 0 then
            ui.text("Empty: press R")
        end
    end)
    ui.panel("top_right", function()
        ui.title(`Score: {state.score}`)
        ui.text(`Raiders left: {math.max(0, ENEMIES_TO_WIN - state.killed)}`)
        ui.text("Left button: shoot    R: reload")
        ui.text("W A S D: walk    Shift: run    Space: jump")
    end)
    if state.over then
        ui.panel("centre", function()
            ui.title(if state.over == "won" then "You won!" else "You were shot down")
            ui.text(`Score: {state.score}`)
            ui.button("restart", "Play again (Enter)")
        end)
    elseif state.hurt > 0 then
        ui.panel("top", function() ui.title("You are hit!") end)
    elseif state.marker > 0 then
        ui.panel("top", function() ui.text("Hit") end)
    end
end

return Main
