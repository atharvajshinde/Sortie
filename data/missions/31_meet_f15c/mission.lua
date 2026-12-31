-- What is special about the F-15C: two engines, and nothing that warns of a flame.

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
        return finish("lost", "Aircraft lost", "Keep your height while you look around. Try again.")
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

    if stage == 0 and p.engines_on == 1 then
        next_stage()
    elseif stage == 1 and held(p.engines_on == 1 and p.climb_mps > -5) > 10 then
        next_stage()
    elseif stage == 2 and p.engines_on == 2 then
        next_stage()
    elseif stage == 3 and ctx.bandit_dist_m < 500 then
        next_stage()
    end

    if stage == 0 then
        return say("1/4  Shut one engine down",
            "Close the fuel cutoff of one engine. The other one carries you.")
    elseif stage == 1 then
        return say(string.format("2/4  Hold your height, %.0f m", p.alt_m),
            "Add power and fly level for ten seconds. A jet with two engines comes home on one.")
    elseif stage == 2 then
        return say("3/4  Start it again",
            "Open the fuel again. While you are fast the air turns the engine. If you are slow, the list shows you the starter.")
    elseif stage == 3 then
        return say(string.format("4/4  Join the drone, %.1f km", ctx.bandit_dist_m / 1000),
            "Nothing in this jet sees the flame of a missile, so your eyes have to. Find the drone and fly up to it.")
    end
    return finish("won", "You saw it first",
        string.format("%.0f m away, and it never knew.", ctx.bandit_dist_m))
end
