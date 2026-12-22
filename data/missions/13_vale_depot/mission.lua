-- Depot at dawn: destroy four of eight targets, then leave to the south.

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
        return finish("lost", "Viper 1 down", "Let Viper 2 draw the fighters off before you attack.")
    end
    local wrecked = ctx.ground.total - ctx.ground.alive
    if stage == 0 and wrecked >= 4 then
        stage = 1
    end
    if stage == 1 and ctx.waypoints[2].horiz_dist_m < 5000 then
        stage = 2
    end

    if stage == 0 then
        return say(string.format("1/2  Destroy four targets at the depot, %d of 4, %.1f km", wrecked,
            ctx.waypoints[1].horiz_dist_m / 1000),
            "Two bombs near the containers, then the gun. Climb for the dive, stay low before it.", 1)
    elseif stage == 1 then
        return say(string.format("2/2  Leave to the south, %.1f km", ctx.waypoints[2].horiz_dist_m / 1000),
            "The depot burns. Go home.", 2)
    end
    return finish("won", "Depot destroyed",
        string.format("%d of %d targets in %.0f s, %d kills in the air.", wrecked, ctx.ground.total,
            ctx.time_s, p.kills))
end
