-- Fuel: what it costs to be fast, and a leak.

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

local held_s = 0
local before_s = 0
local burner = 0

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "A leaking jet still flies like a whole one until the tank is empty. Fly again.")
    end
    local dt = ctx.time_s - before_s
    before_s = ctx.time_s
    local flow = p.fuel_flow_kg_s

    if stage == 0 then
        burner = math.max(burner, flow)
        held_s = p.burner > 0.5 and held_s + dt or 0
        if held_s > 3 then
            stage = 1
            held_s = 0
        end
    elseif stage == 1 then
        local saves = flow < 1.3 and p.speed_mps > 130 and p.climb_mps > -8
        held_s = saves and held_s + dt or 0
        if held_s > 12 then
            stage = 2
        end
    elseif stage == 2 then
        if not p.on_ground and p.fuel_kg < 5 then
            return finish("lost", "Out of fuel", "The leak was faster than you. Turn for home at once, and fly at half throttle.")
        end
        if p.on_ground and p.ground_speed_mps < 20 and ctx.runway.dist_m <= 1650 then
            stage = 3
        end
    end

    if stage == 0 then
        return say(string.format("1/3  Light the burner, %.0f kg a minute", flow * 60),
            "Hold Shift until the burner lights, and watch the fuel flow for three seconds.")
    elseif stage == 1 then
        return say(string.format("2/3  Save fuel, %.0f kg a minute", flow * 60),
            "Throttle back to about half (Ctrl) and fly level. Less than 78 kg a minute for twelve seconds will do.")
    elseif stage == 2 then
        local answer = say(string.format("3/3  Land on runway 34, %.0f kg left", p.fuel_kg),
            "A tank is leaking. Follow the diamond home and land before it is empty.", 1)
        answer.breaks = { "Tank(0)" }
        return answer
    end
    return finish("won", "Home with a leak",
        string.format("%.0f kg left. The burner took %.0f kg a minute.", p.fuel_kg, burner * 60))
end
