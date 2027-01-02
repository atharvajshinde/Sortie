-- First flight: turn, climb, speed, G, and a gate to fly through.

local stage = 0

local function say(objective, message, waypoint)
    return {
        status = "active",
        objective = objective,
        message = message,
        waypoint_idx = waypoint,
        completed_stages = stage,
    }
end

local function finish(status, objective, message)
    return {
        status = status,
        objective = objective,
        message = message,
        completed_stages = stage,
    }
end

local function down(p)
    return p.crashed or p.destroyed
end

-- Difference between two headings, 0 to 180 degrees.
local function apart(a, b)
    local d = math.abs(a - b) % 360
    return math.min(d, 360 - d)
end

local held_s = 0
local last_s = 0

-- True once `ok` has stayed true for `need_s` seconds.
local function held(ctx, ok, need_s)
    local dt = ctx.time_s - last_s
    last_s = ctx.time_s
    held_s = ok and held_s + dt or 0
    if held_s < need_s then
        return false
    end
    held_s = 0
    return true
end

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "Look at the height on the right of the HUD. Fly again.")
    end

    if stage == 0 and held(ctx, apart(p.heading_deg, 90) < 12 and math.abs(p.bank_deg) < 20, 2) then
        stage = 1
    end
    if stage == 1 and p.alt_m > 3500 then
        stage = 2
    end
    if stage == 2 and p.mach > 0.95 then
        stage = 3
    end
    if stage == 3 and held(ctx, p.g > 5, 1.5) then
        stage = 4
    end
    if stage == 4 and ctx.waypoints[2].horiz_dist_m < 1000 then
        stage = 5
    end

    if stage == 0 then
        return say("1/5  Turn right to heading 090",
            "Move the mouse right to bank, and back to level out. Or roll with D and pull with S. Hold 090: the number at the top of the HUD.")
    elseif stage == 1 then
        return say(string.format("2/5  Climb above 3,500 m, now %.0f m", p.alt_m),
            "Move the mouse forward, or pull gently with S. Hold Shift for more throttle, so that the speed does not fall away.")
    elseif stage == 2 then
        return say(string.format("3/5  Go faster than Mach 0.95, now %.2f", p.mach),
            "Hold Shift until the burner lights, and lower the nose a little. M on the HUD is your Mach number.")
    elseif stage == 3 then
        return say(string.format("4/5  Pull more than 5 G for a second and a half, now %.1f", p.g),
            "Bank steeply and pull hard. If your sight goes grey, ease off.")
    elseif stage == 4 then
        return say(string.format("5/5  Fly over the gate, %.1f km", ctx.waypoints[2].horiz_dist_m / 1000),
            "Fly to the yellow diamond. If you see a yellow arrow instead, turn that way. Any height will do.", 2)
    end
    return finish("won", "First flight complete",
        string.format("Turn, climb, speed and G flown in %.0f s.", ctx.time_s))
end
