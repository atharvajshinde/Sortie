-- Four against two.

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
        return finish("lost", "Viper 1 down", string.format("%d of 4 bandits destroyed.", stage))
    end
    if ctx.enemies_alive == 0 then
        return finish("won", "All four are down",
            string.format("%.0f s, %d kills of your own.", ctx.time_s, p.kills))
    end
    return say(string.format("Destroy four bandits, %d of 4, nearest %.1f km", stage, ctx.bandit_dist_m / 1000),
        "Shoot first, from far out, then turn away. Do not stay in a turning fight with four.", 1)
end
