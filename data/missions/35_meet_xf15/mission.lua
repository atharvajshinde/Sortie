-- What is special about the XF-15: steep angles, speed and thirst.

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

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "At such angles the jet falls fast. Try again, and lower the nose sooner.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s
    -- How long something has been so without a break.
    local function held(is_so)
        held_s = is_so and held_s + dt or 0
        return held_s
    end
    local function next_stage()
        stage = stage + 1
        held_s = 0
    end

    if stage == 0 and held(p.aoa_deg > 31) > 2 then
        next_stage()
    elseif stage == 1 and p.mach > 1.5 then
        next_stage()
    end

    if stage == 0 then
        return say(string.format("1/2  Nose up to 35 degrees, %.0f now", p.aoa_deg),
            "Throttle back below five hundred kilometres an hour, then hold the stick all the way back.")
    elseif stage == 1 then
        return say(string.format("2/2  Mach 1.5, %.2f now", p.mach),
            "Now lower the nose and light both burners. This is what the jet was built for, and you can watch the fuel go.")
    end
    return finish("won", "Slow and fast",
        string.format("The burners took %.0f kg a minute.", p.fuel_flow_kg_s * 60))
end
