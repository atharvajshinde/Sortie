-- What is special about the F-16C: nine G, and only one engine.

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
        return finish("lost", "Aircraft lost", "With one engine, height is your reserve. Try again, and start the engine sooner.")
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

    if stage == 0 and held(p.g > 8.3) > 0.5 then
        next_stage()
    elseif stage == 1 and held(p.engines_on == 0) > 8 then
        next_stage()
    elseif stage == 2 and p.engines_on == 1 and p.generator_power then
        next_stage()
    end

    if stage == 0 then
        return say(string.format("1/3  Pull 9 G, %.1f G now", p.g),
            "Stay fast, bank steeply, then hold the stick all the way back. The computer stops at nine G.")
    elseif stage == 1 then
        return say("2/3  Shut the engine down",
            "Now see what one engine means. Level the wings, close the fuel cutoff and wait until it has run down.")
    elseif stage == 2 then
        return say(string.format("3/3  Start it again, %.0f m left", p.agl_m),
            "Keep the nose a little down and open the fuel again. While you are fast the air turns the engine. If you are slow, use the starter. It has two bottles.")
    end
    return finish("won", "It runs again",
        string.format("You had %.0f m left below you.", p.agl_m))
end
