-- Emergencies: no oxygen, then no hydraulics and no generator.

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

local broken = {}

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "First fly the jet, then read the list. Fly again.")
    end

    if stage == 0 and ctx.time_s > 6 then
        stage = 1
        broken = { "Oxygen", "Cooling" }
    elseif stage == 1 and p.alt_m < 3300 then
        stage = 2
        broken = { "Pump(0)", "Generator(0)" }
    elseif stage == 2 and p.gear_down then
        stage = 3
    elseif stage == 3 and p.on_ground and p.ground_speed_mps < 20 and ctx.runway.dist_m <= 1650 then
        stage = 4
    end

    local answer
    if stage == 0 then
        answer = say("Fly level", "All is well at nine thousand metres. For the moment.")
    elseif stage == 1 then
        answer = say(string.format("1/3  No oxygen: go below 3,300 m, %.0f m now", p.alt_m),
            "The air is thin up here and your mask is empty. Emergency oxygen on, throttle back, nose down, now.")
    elseif stage == 2 then
        answer = say("2/3  Wheels down",
            "A pump and a generator are gone. Slow down and lower the gear (G). If it hangs, use the emergency release.", 1)
    elseif stage == 3 then
        answer = say(string.format("3/3  Land on runway 34, %.1f km", ctx.runway.dist_m / 1000),
            "Three green lights. Land straight ahead, and hold the brake (K) in one go until you stop.", 1)
    else
        return finish("won", "Home in one piece",
            "The card beside you has the list for every trouble, and I does its next step.")
    end
    answer.breaks = broken
    return answer
end
