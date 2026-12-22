-- The ace: one against one.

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
        return finish("lost", "The ace wins", "Keep your speed above 300 kt and never fly straight in front of it.")
    end
    if ctx.enemies_alive == 0 then
        stage = 1
        return finish("won", "The ace is down",
            string.format("%.0f s, %d gun hits, %d missiles left.", ctx.time_s, p.hits, p.aim9_count))
    end
    return say(string.format("Shoot down the ace, %.1f km", ctx.bandit_dist_m / 1000),
        "It turns as well as you do and wastes no flares. Fight for the position behind it.")
end
