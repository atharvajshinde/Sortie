-- Cold start: bring a dark jet to life, taxi to the runway, take off.

local stage = 0
local taxi_from_s = 0

local function report(status, objective, message, waypoint)
    return {
        status = status,
        objective = objective,
        message = message,
        waypoint_idx = waypoint,
        completed_stages = stage,
    }
end

function step(ctx)
    local p = ctx.player
    local runway = ctx.waypoints[1]
    if p.crashed or p.destroyed then
        return report("lost", "Aircraft lost", "Taxi below 15 m/s, and slower in turns. Fly again.")
    end

    local ready = p.engine_running and p.generator_power and not p.wheels_held
    if stage == 0 and ready then
        stage = 1
        taxi_from_s = ctx.time_s
    end
    if stage == 1 and runway.horiz_dist_m < 45 then
        stage = 2
    end
    if stage <= 2 and not p.on_ground and p.agl_m > 30 then
        stage = 3
    end
    if stage == 3 and p.agl_m > 150 and not p.gear_down then
        stage = 4
    end

    if stage == 0 then
        -- The checklist card of the cockpit covers this one.
        return report("active", "1/4  Start the jet",
            "Follow the ring from switch to switch, or let the jet start by itself.")
    elseif stage == 1 then
        return report("active", string.format("2/4  Taxi to runway 34, %.0f m", runway.horiz_dist_m),
            string.format("A little throttle, then steer with the rudder keys. %.0f m/s now, 12 is enough and 5 in turns.",
                p.ground_speed_mps), 1)
    elseif stage == 2 then
        return report("active", "3/4  Line up and take off",
            "Point along the runway, full throttle, and pull gently from 75 m/s.")
    elseif stage == 3 then
        return report("active", string.format("4/4  Gear up and climb, %.0f m above the ground", p.agl_m),
            "Raise the gear and climb above 150 m.")
    end
    return report("won", "In the air",
        string.format("Started in %.0f s, and airborne %.0f s later.", taxi_from_s, ctx.time_s - taxi_from_s))
end
