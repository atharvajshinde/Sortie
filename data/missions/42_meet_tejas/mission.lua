-- What is special about the Tejas: a delta wing without a tailplane.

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
        return finish("lost", "Aircraft lost", "A nose held high costs speed, and then height. Lower it sooner, and try again.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s
    carried = carried or p.aim9_count
    -- How long something has been so without a break.
    local function held(is_so)
        held_s = is_so and held_s + dt or 0
        return held_s
    end
    local function next_stage()
        stage = stage + 1
        held_s = 0
    end

    if stage == 0 and p.aim9_count < carried then
        next_stage()
    elseif stage == 1 and p.bank_deg < -50 then
        next_stage()
    elseif stage == 2 and p.bank_deg > 50 then
        next_stage()
    elseif stage == 3 and held(p.aoa_deg > 18) > 2 then
        next_stage()
    end

    local answer
    if stage == 0 then
        answer = say("1/4  Fire a heat seeker",
            "Point the nose at the drone, lock it and fire an R-73. It hangs under the tip of the wing.")
    elseif stage == 1 then
        answer = say(string.format("2/4  Bank left, %.0f degrees", -p.bank_deg),
            "There is no tailplane. The flaps along the wing do its work and roll the jet too. Bank to the left, more than fifty degrees.")
    elseif stage == 2 then
        answer = say(string.format("3/4  Bank right, %.0f degrees", p.bank_deg),
            "And now to the right, as fast as it goes.")
    elseif stage == 3 then
        answer = say(string.format("4/4  Nose 18 degrees above the path, now %.0f", p.aoa_deg),
            "Level the wings and take the power off. When you are slow, hold the stick all the way back. The computer keeps the wing from stalling.")
    else
        return finish("won", "You have met it",
            string.format("It still flies at %.0f m/s.", p.speed_mps))
    end
    return answer
end
