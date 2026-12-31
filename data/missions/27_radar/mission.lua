-- Radar: search, one target alone, and the modes for close combat.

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
        return finish("lost", "Aircraft lost", "Look out of the window now and then. Fly again.")
    end
    if ctx.enemies_alive == 0 then
        return finish("lost", "No target left", "The drones were there to be looked at. Fly again, and keep the weapons safe.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s

    local good = p.radar_locked
        and (stage == 0 or stage == 1 and p.radar_mode == "single" or stage == 2 and p.radar_mode == "combat")
    held_s = good and held_s + dt or 0
    if stage < 3 and held_s > 3 then
        stage = stage + 1
        held_s = 0
    end

    if stage == 0 then
        return say("1/3  Lock a drone",
            "Every square on the radar page is a jet. Tab locks the nearest one ahead of you.")
    elseif stage == 1 then
        return say("2/3  Follow it alone",
            "Press the mode button beside the radar page until it says STT. The radar now looks at one jet only, and farther.")
    elseif stage == 2 then
        return say(string.format("3/3  Close combat, %.1f km", ctx.bandit_dist_m / 1000),
            "Choose a mode that begins with ACM and point the nose at a drone. Within 18 km the radar locks it by itself.")
    end
    return finish("won", "Radar understood", "Search to find them, STT to hold one, ACM when it gets close.")
end
