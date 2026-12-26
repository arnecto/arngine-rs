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

-- The bodycam: you see through a small camera that you wear. B switches it off and on.
local BODYCAM = true          -- begin with it
local BODYCAM_FOV = 96        -- like FOV; the wide lens brings the middle nearer again
-- What it does to the picture, each from 0, which is off, to 1; exposure and contrast from -1.
local PICTURE = {
    wide_lens = 0.85,         -- the edges bulge; the middle, where you aim, stays
    vignette = 0.6,           -- dark corners
    grain = 0.35,             -- the noise of the small sensor
    fringe = 0.5,             -- coloured edges far from the middle
    exposure = 0.08,          -- brighter
    contrast = 0.2,           -- harder
    desaturate = 0.35,        -- less colour
    smear = 0.35,             -- blurred while you turn
}
-- How it moves with you. Your shots go to the middle of the picture, however it moves.
local BOB = 0.035             -- how far each step lets it sink, in metres
local BOB_SIDE = 0.025        -- and how far the steps swing it to the sides
local BOB_ROLL = 0.6          -- and tip it, in degrees
local STRIDE = 1.7            -- the metres that two steps take
local LEAN = 2.5              -- how far it leans when you walk to the side, in degrees
local KICK = 0.9              -- how far a shot throws it up, in degrees
local KICK_LEFT = 0.84        -- what is left of that after each 1/60 of a second
local SHAKE = 2.2             -- how far a hit shakes it, in degrees
local SHAKE_LEFT = 0.9        -- what is left of that after each 1/60 of a second
local RIFLE_LAG = 0.45        -- how much of each turn the rifle stays behind; 0 is nothing
local RIFLE_LAG_MOST = 5      -- but never more than this, in degrees
local RIFLE_LAG_LEFT = 0.86   -- what is left of that after each 1/60 of a second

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

-- You and the raiders are the soldier and the raider with bones. Their rifles are two meshes,
-- the rifle and its magazine, each held at a bone of its own, so that a reload moves the magazine.
local SOLDIER = "models/soldier_rigged.glb"
local ARMS = "models/soldier_arms.glb" -- only his arms: what you see of yourself
local RIFLE = "models/rifle_parts.glb"
local RAIDER = "models/raider_rigged.glb"
local RAIDER_RIFLE = "models/raider_rifle_parts.glb"
local MUZZLE = 0.6            -- from the hand to the mouth of the barrel, in metres
local BORE = 0.08             -- and from the hand up to the line of the barrel

-- The metres a second at which the feet of the clips do not slide, and how many rounds of
-- steps a second they make.
local WALK, WALK_ROUNDS = 1.2, 1
local RUN, RUN_ROUNDS = 3.2, 1.5
local RELOAD_CLIP = 3         -- the seconds of the clip `reload`

-- Your view. You see the arms of the soldier as he aims, placed so that the grip of his rifle
-- is `ahead` of your eyes, to the `right` and `down`, in metres. The barrel points to the middle
-- of the picture, which it meets at `meets` metres; `math.huge` lets it point straight ahead.
-- While you reload, the grip goes elsewhere and the rifle tips up by `tilt` degrees, so that you
-- see the magazine go and come.
local HOLD = {
    plain = { ahead = 0.06, right = 0.17, down = 0.18, meets = math.huge },
    plain_reload = { ahead = 0.18, right = 0.3, down = 0.0, tilt = 30 },
    -- As a camera on your chest sees it: the rifle comes from below, near the middle.
    bodycam = { ahead = 0.36, right = 0.05, down = 0.27, meets = 3 },
    bodycam_reload = { ahead = 0.24, right = 0.26, down = 0.05, tilt = 30 },
}
-- And this is where that grip is on him: ahead of, above and right of the point between his feet.
local AIM_GRIP = vector.create(0.352, 1.434, 0.114)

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
-- Where the camera and your arms are

-- Gives a soldier or a raider his rifle.
local function hold_rifle(who, file)
    game.attach(who, "weapon", file, "rifle")
    game.attach(who, "magazine", file, "magazine")
end

-- What is right of and above somebody who looks along `ahead`, which has this yaw, and leans
-- `roll` degrees to his right.
local function sides(yaw, ahead, roll)
    local right = vector.normalize(vector.cross(game.direction(yaw, 0), UP))
    local over = vector.cross(right, ahead)
    local cos, sin = math.cos(math.rad(roll)), math.sin(math.rad(roll))
    return right * cos - over * sin, over * cos + right * sin
end

-- Where the barrel that somebody holds points, and a place on its line, beside his hand.
local function barrel_of(who)
    local hand, rotation = game.bone_pose(who, "weapon")
    local barrel = game.direction(rotation.x, rotation.y)
    local _, over = sides(rotation.x, barrel, rotation.z)
    return barrel, hand + over * BORE
end

-- A flash at the mouth of the barrel that somebody holds, blown towards `way`.
local function flash(who, way, count, speed, size)
    local barrel, from = barrel_of(who)
    local muzzle = from + barrel * MUZZLE
    game.emit("sparks", muzzle, way or barrel, nil, count, speed, size)
    return muzzle
end

-- How the camera and the rifle move with your body, all at rest.
local function still()
    return {
        pace = 0, stride = 0, lean = 0,
        climb = 0, aside = 0, shake = 0,
        lag_yaw = 0, lag_pitch = 0,
    }
end

-- The rifle stays behind a turn of the view, in degrees to the right and up, and comes back.
local function drag_rifle(body, right, up)
    local function lag(now, more)
        return math.clamp((now + more * RIFLE_LAG) * RIFLE_LAG_LEFT, -RIFLE_LAG_MOST, RIFLE_LAG_MOST)
    end
    body.lag_yaw, body.lag_pitch = lag(body.lag_yaw, right), lag(body.lag_pitch, -up)
end

-- Where the picture is taken from in this step. `state.camera` is also where your shots come
-- from and go to, so that what is in the middle of the picture is what you hit.
local function carry_camera(state)
    local camera, body = state.camera, state.body
    if not state.bodycam then
        camera.eye, camera.yaw, camera.pitch, camera.roll = state.eye, state.yaw, state.pitch, 0
        return
    end
    -- The steps, by how fast you really go.
    local going = flat(game.velocity(state.me) or vector.zero)
    local speed = vector.magnitude(going)
    local pace = if game.on_ground(state.me) then speed / SPEED else 0
    body.pace += (pace - body.pace) * 0.15
    body.stride = (body.stride + speed / 60 / STRIDE) % 1
    local swing = math.sin(body.stride * 2 * math.pi) * body.pace
    local sink = (0.5 - 0.5 * math.cos(body.stride * 4 * math.pi)) * body.pace
    local right = vector.cross(game.direction(state.yaw, 0), UP)
    local aside = math.clamp(vector.dot(going, right) / SPEED, -1, 1)
    body.lean += (aside * LEAN - body.lean) * 0.12
    -- Shots and hits.
    body.climb *= KICK_LEFT
    body.aside *= KICK_LEFT
    body.shake *= SHAKE_LEFT
    local shake, time = body.shake * SHAKE, game.time()
    camera.eye = state.eye + right * (swing * BOB_SIDE) - UP * (sink * BOB)
    camera.yaw = state.yaw + body.aside + 0.6 * shake * math.sin(time * 71)
    camera.pitch = math.clamp(state.pitch + body.climb + shake * math.sin(time * 53), -89, 89)
    camera.roll = body.lean + swing * BOB_ROLL + shake * math.sin(time * 43)
end

local function view(state)
    local camera, body = state.camera, state.body
    game.set_camera(
        camera.eye,
        camera.eye + game.direction(camera.yaw, camera.pitch),
        if state.bodycam then BODYCAM_FOV else FOV,
        camera.roll
    )
    for effect, strength in PICTURE do
        game.set_screen_effect(effect, if state.bodycam then strength else 0)
    end
    local yaw = camera.yaw + body.lag_yaw
    local up_down = math.clamp(camera.pitch + body.lag_pitch, -89, 89)
    local ahead = game.direction(yaw, up_down)
    local right, over = sides(yaw, ahead, camera.roll)
    -- The arms turn about your eyes with your view, a little behind it. Recoil and reload are
    -- clips; a shot also pushes them back a little. `lift` goes to 1 as a reload
    -- begins, and back to 0 as it ends.
    local lift = math.clamp(math.min(steps(RELOAD_TIME) - state.reload, state.reload) / 14, 0, 1)
    local hold = if state.bodycam then HOLD.bodycam else HOLD.plain
    local other = if state.bodycam then HOLD.bodycam_reload else HOLD.plain_reload
    local function now(name)
        return hold[name] + (other[name] - hold[name]) * lift
    end
    local grip = camera.eye + ahead * (now("ahead") - state.kick * 0.03) + right * now("right") - over * now("down")
    -- Where the barrel points, in the measure of the picture: to its middle, or up in a reload.
    local far = hold.meets - hold.ahead
    local tip = math.rad(other.tilt) * lift + math.atan((hold.down - BORE) / far) * (1 - lift)
    local turn = math.atan(hold.right / far) * (1 - lift)
    local level = ahead * math.cos(turn) - right * math.sin(turn)
    local along = level * math.cos(tip) + over * math.sin(tip)
    local above = over * math.cos(tip) - level * math.sin(tip)
    local feet = grip - along * AIM_GRIP.x - above * AIM_GRIP.y - vector.cross(along, above) * AIM_GRIP.z
    -- The same as a yaw, a pitch and a roll.
    local arms_yaw = yaw_of(along)
    local beside, upright = sides(arms_yaw, along, 0)
    local roll = math.deg(math.atan2(vector.dot(above, beside), vector.dot(above, upright)))
    game.place(state.arms, feet, vector.create(arms_yaw, math.deg(math.asin(math.clamp(along.y, -1, 1))), roll))
end

-- What your hands do: those that you see, and those of the body that casts your shadow, which
-- does it from the spine up while its legs walk.
local function hands(state, clip, looped, rate, fade)
    game.play_animation(state.arms, clip, looped, rate, fade)
    game.play_animation(state.me, clip, looped, rate, fade, "spine")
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
    -- You are a whole soldier who stands where you stand, but only his shadow is seen: he
    -- would be in the way of your eyes.
    state.me = game.spawn_character(feet, yaw, SOLDIER)
    game.set_seen_in(state.me, "shadow")
    hold_rifle(state.me, RIFLE)
    state.eye = feet + UP * EYES
    state.yaw, state.pitch = yaw, 0
    state.bodycam, state.body, state.camera = BODYCAM, still(), {}
    state.health, state.ammo, state.score = HEALTH, MAGAZINE, 0
    state.reload, state.cooldown, state.kick = 0, 0, 0
    state.hurt, state.marker = 0, 0
    state.enemies, state.corpses = {}, {}
    state.sent, state.killed = 0, 0
    state.next_spawn = steps(1)
    state.over = nil
    -- What you see of yourself is only a picture: your shots and your body go through it, and
    -- it turns with your view, so it casts no shadow.
    state.arms = game.spawn(ARMS, feet, false)
    game.set_solid(state.arms, false)
    game.set_seen_in(state.arms, "picture")
    hold_rifle(state.arms, RIFLE)
    game.play_animation(state.me, "idle", true, 1, 0)
    hands(state, "aim", true, 1, 0)
    game.capture_mouse(true)
    game.show_crosshair(true)
    carry_camera(state)
    view(state)
end

local function finish(state, how)
    state.over = how
    game.capture_mouse(false)
    game.show_crosshair(false)
    game.walk(state.me, vector.zero)
    game.play_animation(state.me, "idle", true, 1, 0.3)
    game.stop_animation(state.me, "upper", 0.3)
    for _, enemy in state.enemies do
        game.walk(enemy.body, vector.zero)
        game.play_animation(enemy.body, "idle", true, 1, 0.3)
        game.stop_animation(enemy.body, "upper", 0.3)
    end
    sound("part_clank.wav", 1, if how == "won" then 1.6 else 0.6)
end

local function hurt(state, damage)
    if state.over then
        return
    end
    state.health = math.max(0, state.health - damage)
    state.hurt = steps(0.6)
    if state.bodycam then
        state.body.shake = math.min(1, state.body.shake + damage / STRIKE_DAMAGE)
    end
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
        health = ENEMY_HEALTH,
        yaw = yaw,
        -- They look for you in different steps.
        look = state.sent % 6,
    }
    hold_rifle(enemy.body, RAIDER_RIFLE)
    game.play_animation(enemy.body, "idle", true, 1, 0)
    fresh(enemy, at)
    table.insert(state.enemies, enemy)
end

local function raider_shoots(state, enemy)
    -- The recoil, on top of whatever he does.
    game.add_animation(enemy.body, "shoot", false, 1, 0.05, "spine")
    local muzzle = flash(enemy.body, nil, 5, 0.5, 0.6)
    sound("impact_heavy.wav", 0.6, 1.3, muzzle)
    if game.random() < ACCURACY then
        hurt(state, SHOT_DAMAGE)
    end
end

-- The clips of a raider's legs, or of yours, by how fast he who looks along `yaw` really goes.
local function step_out(who, yaw)
    local velocity = game.velocity(who)
    local going = if velocity then flat(velocity) else vector.zero
    local speed = vector.magnitude(going)
    if speed < 0.2 then
        game.play_animation(who, "idle", true, 1, 0.2)
    else
        -- From walking to running, and as fast as it takes for the feet not to slide.
        local run = math.clamp((speed - WALK) / (RUN - WALK), 0, 1)
        local metres = WALK / WALK_ROUNDS + (RUN / RUN_ROUNDS - WALK / WALK_ROUNDS) * run
        local rounds = WALK_ROUNDS + (RUN_ROUNDS - WALK_ROUNDS) * run
        local rate = math.clamp(speed / (metres * rounds), 0, 4)
        -- One who backs off plays his steps backwards.
        if vector.dot(going, game.direction(yaw, 0)) < -0.3 * speed then
            rate = -rate
        end
        game.play_animation(who, "walk", true, rate, 0.2, nil, "run", run)
    end
end

local function animate(enemy, aiming)
    step_out(enemy.body, enemy.yaw)
    -- From the spine up he aims, also while he walks.
    if aiming then
        game.play_animation(enemy.body, "aim", true, 1, 0.25, "spine")
    else
        game.stop_animation(enemy.body, "upper", 0.25)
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
            raider_shoots(state, enemy)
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

    animate(enemy, enemy.sees and distance <= SHOOT_RANGE)
end

local function fall(state, index)
    local enemy = table.remove(state.enemies, index)
    local feet = game.pose(enemy.body)
    local was = game.animation(enemy.body, "upper") or game.animation(enemy.body) or "idle"
    game.remove(enemy.body)
    -- A character is always in the way, so the body that lies is a still model that is only
    -- seen: you and your shots go through it. It begins as he stood and falls; the clip lays
    -- his rifle down beside him.
    local corpse = game.spawn(RAIDER, feet, false, 1, "box", vector.create(enemy.yaw, 0, 0))
    game.set_solid(corpse, false)
    hold_rifle(corpse, RAIDER_RIFLE)
    game.play_animation(corpse, was, true, 1, 0)
    game.play_animation(corpse, "death", false, 1, 0.15)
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
    local eye, way = state.camera.eye, game.direction(state.camera.yaw, state.camera.pitch)
    if state.bodycam then
        -- Seen from the next step on: this shot goes where the picture shows.
        state.body.climb += KICK
        state.body.aside += KICK * 0.4 * math.sin(state.ammo * 2.4)
    end
    game.add_animation(state.arms, "shoot", false, 1, 0.02)
    game.add_animation(state.me, "shoot", false, 1, 0.02, "spine")
    flash(state.arms, way, 4, 0.4, 0.5)
    sound("impact_heavy.wav", 0.45, 1.8)

    local wall, point, out, object = wall_hit(state, eye, way)
    local index, distance, part = raider_hit(state, eye, way)
    if index and distance < wall then
        local enemy = state.enemies[index]
        local where = eye + way * distance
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
        -- The clip, as fast or slow as your reload takes.
        hands(state, "reload", false, math.min(RELOAD_CLIP * 60 / state.reload, 4), 0.1)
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
            hands(state, "aim", true, 1, 0.1)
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
    if state.bodycam then
        drag_rifle(state.body, right * SENSITIVITY, up * SENSITIVITY)
    end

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
    step_out(state.me, state.yaw)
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
    if game.pressed("bodycam") then
        state.bodycam, state.body = not state.bodycam, still()
    end
    move(state)
    carry_camera(state)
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
        ui.text(`B: switch the bodycam {if state.bodycam then "off" else "on"}`)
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
