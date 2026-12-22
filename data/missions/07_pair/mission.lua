-- Pair over the valley: two against two.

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
    stage = ctx.enemies_total - ctx.enemies_alive
    if down(p) then
        return finish("lost", "Viper 1 down", string.format("%d of 2 bandits destroyed.", stage))
    end
    if ctx.enemies_alive == 0 then
        return finish("won", "The valley is clear",
            string.format("Both bandits down in %.0f s, %d by you.", ctx.time_s, p.kills))
    end
    return say(string.format("Destroy both bandits, %d of 2, nearest %.1f km", stage, ctx.bandit_dist_m / 1000),
        "Viper 2 takes the nearest one. Tab to lock the other.", 1)
end
