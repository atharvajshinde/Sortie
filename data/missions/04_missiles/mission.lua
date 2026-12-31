-- Heat seekers: two unarmed drones for the AIM-9M.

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
        return finish("lost", "Aircraft lost", "Fly again, and keep an eye on the ground.")
    end

    local drones_down = ctx.enemies_total - ctx.enemies_alive
    if stage == 0 and drones_down >= 1 then
        stage = 1
    end
    if stage == 1 and drones_down >= 2 then
        stage = 2
    end

    local km = math.max(ctx.bandit_dist_m, 0) / 1000
    local hint = "Tab locks, M selects AIM-9. Keep the target near the nose; at SHOOT, RMB or Enter launches."
    if p.aim9_count == 0 then
        hint = "No AIM-9 left. Switch to GUN with M, then LMB or Space within 600 m."
    end
    if stage == 0 then
        return say(string.format("1/2  Shoot down the first drone, %.1f km", km), hint, 1)
    elseif stage == 1 then
        local answer = say(string.format("2/2  The second one comes towards you, %.1f km", km), hint, 2)
        answer.deploy = 1
        return answer
    end
    return finish("won", "Missile training complete",
        string.format("Two drones down in %.0f s.", ctx.time_s))
end
