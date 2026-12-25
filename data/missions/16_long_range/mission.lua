-- Long range: two against two with radar missiles.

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
        return finish("won", "Both bandits are down",
            string.format("%.0f s, %d kills of your own.", ctx.time_s, p.kills))
    end
    local goal = string.format("Destroy two bandits, %d of 2, nearest %.1f km", stage, ctx.bandit_dist_m / 1000)
    if p.radar_missiles_inbound > 0 then
        return say(goal, "Radar missile. Turn until it is off your wing, and dive. Flares do nothing.", 1)
    end
    return say(goal, "Lock with Tab, fire AIM-120 with RMB or Enter at SHOOT, and be ready to turn away.", 1)
end
