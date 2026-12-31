-- Hold the base: three waves that circle over the runway if nobody stops them.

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

local LIMIT_S = 60
local PAUSE_S = 30
local next_wave_s = 0
local over_base_s = 0
local last_s = 0

function step(ctx)
    local p = ctx.player
    local wave = ctx.groups[stage]
    if wave and wave.alive == 0 and stage < 3 then
        stage = stage + 1
        next_wave_s = ctx.time_s + PAUSE_S
    end
    if down(p) then
        return finish("lost", "Viper 1 down", string.format("%d of 3 waves beaten.", stage))
    end

    local dt = ctx.time_s - last_s
    last_s = ctx.time_s
    local near = ctx.waypoints[1].enemy_dist_m
    if near and near < 3500 then
        over_base_s = over_base_s + dt
    end
    if over_base_s > LIMIT_S then
        return finish("lost", "The base is closed", "Meet them farther out. Fly again.")
    end
    if stage >= 3 then
        return finish("won", "The base stays open",
            string.format("Three waves beaten in %.0f s, %d kills of your own.", ctx.time_s, p.kills))
    end

    local wait_s = next_wave_s - ctx.time_s
    if wait_s > 0 then
        return say(string.format("Wave %d of 3 in %.0f s", stage + 1, wait_s),
            "Climb, get your speed back and stay near the base.", 1)
    end
    local answer = say(
        string.format("Wave %d of 3, nearest %.1f km", stage + 1, math.max(ctx.bandit_dist_m, 0) / 1000),
        string.format("Enemy time over the base: %.0f of %d s.", over_base_s, LIMIT_S), 1)
    answer.deploy = stage
    return answer
end
