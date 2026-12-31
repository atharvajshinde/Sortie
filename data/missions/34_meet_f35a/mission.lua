-- What is special about the F-35A: electric actuators and the bays.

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
        return finish("lost", "Aircraft lost", "You could steer until the end. Watch your height, and try again.")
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
    elseif stage == 1 and held(p.hydraulics < 0.1) > 4 then
        next_stage()
    elseif stage == 2 and p.bank_deg < -50 then
        next_stage()
    elseif stage == 3 and p.bank_deg > 50 then
        next_stage()
    end

    local answer
    if stage == 0 then
        answer = say("1/4  Fire a heat seeker",
            "Point the nose at the drone, lock it and fire. The missiles hang inside, and the doors open for a moment.")
        return answer
    elseif stage == 1 then
        answer = say("2/4  Watch the pressure",
            "Now the hydraulics fail. Any other jet would soon stop answering the stick.")
    elseif stage == 2 then
        answer = say(string.format("3/4  Bank left, %.0f degrees", -p.bank_deg),
            "Electric motors move the tail and the ailerons here. Bank to the left, more than fifty degrees.")
    elseif stage == 3 then
        answer = say(string.format("4/4  Bank right, %.0f degrees", p.bank_deg),
            "And now to the right. It still does what you ask.")
    else
        return finish("won", "It still steers",
            string.format("No pressure, and %.0f degrees of bank.", p.bank_deg))
    end
    answer.breaks = { "Pump(0)", "Pump(1)" }
    return answer
end
