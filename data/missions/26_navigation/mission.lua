-- Finding the way: autopilot, steerpoints and the landing system.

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

local held_s = 0
local before_s = 0

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "Watch your height while you look at the instruments. Fly again.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s

    if stage == 0 then
        held_s = p.autopilot and held_s + dt or 0
        if held_s > 8 then
            stage = 1
        end
    elseif stage == 1 and ctx.waypoints[1].horiz_dist_m < 1500 then
        stage = 2
    elseif stage == 2 and p.landing then
        stage = 3
        held_s = 0
    elseif stage == 3 then
        local l = p.landing
        local on = l and l.glide and math.abs(l.localizer) < 0.6 and math.abs(l.glide) < 0.7 and l.dist_m < 9000
        held_s = on and held_s + dt or 0
        if held_s > 3 then
            stage = 4
        end
    end

    if stage == 0 then
        return say("1/4  Autopilot on",
            "Fly level and press 9. The autopilot holds height and heading until you move the stick.")
    elseif stage == 1 then
        return say(string.format("2/4  Fly to the gate, %.1f km", ctx.waypoints[1].horiz_dist_m / 1000),
            "Turn to the gate and let the autopilot hold again. The HUD counts down the distance.", 1)
    elseif stage == 2 then
        return say("3/4  Choose the landing system",
            "Set the navigation source to ILS: a switch in some jets, a key or a button beside a screen in others.", 2)
    elseif stage == 3 then
        return say(string.format("4/4  Follow the needles, %.1f km", ctx.runway.dist_m / 1000),
            "Fly towards the needles until they cross in the middle: 3 degrees down, straight to the runway.", 2)
    end
    return finish("won", "On the glide path",
        "Keep the needles crossed, gear down, and you land in any weather.")
end
