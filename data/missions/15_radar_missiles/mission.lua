-- Radar missiles: two drones, two AIM-120s.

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
        return finish("lost", "Aircraft lost", "Stay at 5,000 m. Nothing here needs you any lower. Fly again.")
    end
    if ctx.enemies_alive == 0 then
        return finish("won", "Both drones are down", string.format("%.0f s.", ctx.time_s))
    end
    if p.aim120_count == 0 and p.aim9_count == 0 and ctx.missiles_flying == 0 and p.gun_rounds == 0 then
        return finish("lost", "Out of weapons", "Wait for SHOOT before you fire, and keep the target on the radar. Fly again.")
    end

    local goal = string.format("Destroy the drones, %d of 2, nearest %.1f km", stage, ctx.bandit_dist_m / 1000)
    if ctx.missiles_flying > 0 then
        return say(goal, "A counts down to the missile's own radar. Keep the target within 60 degrees until then. T is the time to the hit.", 1)
    end
    if p.aim120_count == 0 then
        return say(goal, "The AIM-120s are gone. Close in and use an AIM-9 or the gun.", 1)
    end
    return say(goal, "Tab locks. M until the HUD shows 120C. Fire with Enter at SHOOT: closer is surer.", 1)
end
