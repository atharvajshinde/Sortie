-- The check flight of the F-22A: a whole flight without a single hint. What the
-- orders ask for was taught in the lessons before.

local stage = 0
local held_s = 0
local before_s = 0

local function report(status, objective, message)
    return {
        status = status,
        objective = objective,
        message = message,
        waypoint_idx = stage >= 4 and 1 or nil,
        completed_stages = stage,
    }
end

function step(ctx)
    local p = ctx.player
    if p.crashed or p.destroyed then
        return report("lost", "Aircraft lost", "No check flight is passed without its jet. Go back to the lesson that you need, then try again.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s
    -- How long something has been so without a break.
    local function held(is_so)
        held_s = is_so and held_s + dt or 0
        return held_s
    end

    local done = false
    if stage == 0 then
        done = p.engine_running and p.generator_power
    elseif stage == 1 then
        done = not p.on_ground and p.agl_m > 600 and not p.gear_down
    elseif stage == 2 then
        done = held(p.aoa_deg > 20 and p.speed_mps < 130) > 3
    elseif stage == 3 then
        done = p.gear_down
    elseif stage == 4 then
        done = p.on_ground and p.ground_speed_mps < 20 and ctx.runway.dist_m <= 1650
    end
    if done then
        stage = stage + 1
        held_s = 0
    end

    local answer
    if stage == 0 then
        answer = report("active", "1/5  Start the jet", "")
    elseif stage == 1 then
        answer = report("active", "2/5  Take off from runway 34, gear up, 600 m above the ground", "")
    elseif stage == 2 then
        answer = report("active", string.format("3/5  Slow, nose high: 20 degrees below 470 km/h, %.0f at %.0f now", p.aoa_deg, p.speed_mps * 3.6), "")
        answer.deploy = 1
    elseif stage == 3 then
        answer = report("active", "4/5  The first hydraulic system fails. Lower the gear", "")
    elseif stage == 4 then
        answer = report("active", string.format("5/5  Land on runway 34, %.1f km", ctx.runway.dist_m / 1000), "")
    else
        return report("won", "Check flight passed", string.format("%.0f minutes, and nobody helped.", ctx.time_s / 60))
    end
    if stage >= 3 then
        answer.breaks = { "Pump(0)" }
    end
    return answer
end
