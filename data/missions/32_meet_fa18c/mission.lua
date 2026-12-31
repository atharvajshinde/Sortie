-- What is special about the F/A-18C: 7.5 G, crossbleed and the probe.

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
        return finish("lost", "Aircraft lost", "Look at your height now and then. Try again.")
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

    if stage == 0 and held(p.g > 6.8) > 0.5 then
        next_stage()
    elseif stage == 1 and held(p.engines_on == 1) > 8 then
        next_stage()
    elseif stage == 2 and p.engines_on == 2 then
        next_stage()
    elseif stage == 3 and p.refuel_door > 0.95 then
        next_stage()
    end

    if stage == 0 then
        return say(string.format("1/4  Pull 7.5 G, %.1f G now", p.g),
            "Stay fast, bank steeply, then hold the stick all the way back. This jet stops at seven and a half G, not at nine.")
    elseif stage == 1 then
        return say("2/4  Shut one engine down",
            "Close the fuel cutoff of one engine and wait until it has run down.")
    elseif stage == 2 then
        return say("3/4  Start it again",
            "Open the fuel again. The wind turns this engine even when you are slow. On the ground the other engine turns it with its air.")
    elseif stage == 3 then
        return say("4/4  Probe out",
            "This jet takes fuel through a probe. Slow down a little and put it out with its switch.")
    end
    return finish("won", "Ready for the tanker",
        string.format("Two engines, one probe, %.0f kg of fuel.", p.fuel_kg))
end
