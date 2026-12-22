-- Convoy: destroy half of it past its fighter, then leave.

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
        return finish("lost", "Viper 1 down", "Deal with the fighter before you look at the ground.")
    end
    local wrecked = ctx.ground.total - ctx.ground.alive
    if stage == 0 and wrecked >= 4 then
        stage = 1
    end
    if stage == 1 and ctx.waypoints[2].horiz_dist_m < 4000 then
        stage = 2
    end

    if stage == 0 then
        return say(string.format("1/2  Destroy four vehicles, %d of 4, %.1f km", wrecked,
            ctx.waypoints[1].horiz_dist_m / 1000),
            "Bomb the middle of the row, then use the gun on trucks. Rounds do little to armour.", 1)
    elseif stage == 1 then
        return say(string.format("2/2  Return to the base, %.1f km", ctx.waypoints[2].horiz_dist_m / 1000),
            "Half the convoy is burning. Leave before more fighters come.", 2)
    end
    return finish("won", "Convoy stopped",
        string.format("%d of %d vehicles destroyed in %.0f s.", wrecked, ctx.ground.total, ctx.time_s))
end
