-- Dive bombing: two groups of three trucks, two bombs and the gun.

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

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "Release above 600 m and pull out at once. Fly again.")
    end
    local wrecked = ctx.ground.total - ctx.ground.alive
    if stage == 0 and ctx.waypoints[1].horiz_dist_m < 4500 then
        stage = 1
    end
    if wrecked >= 3 then
        stage = 2
        return finish("won", "Dive bombing complete",
            string.format("%d trucks destroyed in %.0f s.", wrecked, ctx.time_s))
    end

    if stage == 0 then
        return say(string.format("1/2  Fly to the trucks, %.1f km", ctx.waypoints[1].horiz_dist_m / 1000),
            "Stay near 3,000 m in BOMB mode (M switches weapon).", 1)
    end
    return say(string.format("2/2  Destroy three trucks, %d of 3", wrecked),
        "Dive at 30 degrees, put the bomb ring on the trucks, RMB or Enter drops. LMB or Space fires the gun on trucks too.", 1)
end
