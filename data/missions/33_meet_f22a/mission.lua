-- What is special about the F-22A: turning nozzles, the radar and the bays.

local stage = 0

local function say(objective, message)
    return {
        status = "active",
        objective = objective,
        message = message,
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

local held_s = 0
local before_s = 0
local carried

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "The nose follows the stick here, but the jet still falls when it is slow. Try again.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s
    carried = carried or p.aim120_count
    -- How long something has been so without a break.
    local function held(is_so)
        held_s = is_so and held_s + dt or 0
        return held_s
    end
    local function next_stage()
        stage = stage + 1
        held_s = 0
    end

    if stage == 0 and p.radar_locked and ctx.bandit_dist_m > 30000 then
        next_stage()
    elseif stage == 0 and ctx.bandit_dist_m < 30000 then
        return finish("lost", "Too near", "This radar sees a jet at more than forty kilometres. Lock it sooner.")
    elseif stage == 1 and p.aim120_count < carried then
        next_stage()
    elseif stage == 2 and held(p.aoa_deg > 20 and p.speed_mps < 130) > 3 then
        next_stage()
    end

    if stage == 0 then
        return say(string.format("1/3  Lock the drone, %.0f km", ctx.bandit_dist_m / 1000),
            "Your radar sees farther than any other here. Lock the drone now, long before it could see you.")
    elseif stage == 1 then
        return say(string.format("2/3  Fire an AIM-120, %.0f km", ctx.bandit_dist_m / 1000),
            "Fly towards it and fire a radar missile. The doors open only for that moment, because open doors show on a radar.")
    elseif stage == 2 then
        return say(string.format("3/3  Slow, nose high: %.0f degrees, %.0f km/h", p.aoa_deg, p.speed_mps * 3.6),
            "Throttle back, then hold the stick back. The nozzles turn and keep the nose up when the wings no longer can.")
    end
    return finish("won", "The nose still follows",
        string.format("%.0f degrees at %.0f km/h.", p.aoa_deg, p.speed_mps * 3.6))
end
