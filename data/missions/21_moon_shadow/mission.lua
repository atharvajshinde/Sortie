-- Racing the moon: stay in its shadow for 74 seconds, then land.

local GOAL_S = 74
-- The shadow leaves the map here, metres east.
local END_X_M = 78000

local total_s = 0
local last_s = 0
local home = false

local function answer(status, objective, message, waypoint)
    return {
        status = status,
        objective = objective,
        message = message or "",
        waypoint_idx = waypoint,
        completed_stages = home and 1 or 0,
        -- Won: the shadow runs off to the east and gives the daylight back.
        eclipse_leaves = home,
    }
end

local function race(e)
    if e.total then
        return answer("active", string.format("%.0f / %d s", total_s, GOAL_S), nil, 1)
    end
    local km = math.max(math.sqrt(e.ahead_m ^ 2 + e.right_m ^ 2) - e.radius_m, 0) / 1000
    local side = e.ahead_m > 0 and "behind" or "ahead"
    if math.abs(e.right_m) > math.abs(e.ahead_m) then
        side = e.right_m > 0 and "left" or "right"
    end
    return answer("active", string.format("Shadow %.1f km %s", km, side), nil, 1)
end

function step(ctx)
    local p, e = ctx.player, ctx.eclipse
    local dt = ctx.time_s - last_s
    last_s = ctx.time_s
    if p.crashed or p.destroyed then
        return answer("lost", "XF-15 down", string.format("%.0f s in the shadow.", total_s), 2)
    end

    if not home then
        if e.total then
            total_s = total_s + dt
        end
        if total_s >= GOAL_S then
            home = true
        elseif e.x > END_X_M then
            return answer("lost", "The shadow is gone",
                string.format("%.0f of %d s.", total_s, GOAL_S), 2)
        else
            return race(e)
        end
    end

    if p.on_ground and p.ground_speed_mps < 20 and ctx.runway.dist_m <= 1650 then
        return answer("won", "Down", "74 seconds in the dark.", 2)
    end
    local km = ctx.runway.dist_m / 1000
    -- The shadow lets the jet go high above the runway, far too fast for wheels.
    local message = km < 25 and p.agl_m < 2500 and "Gear (G). Touch down below 160 kt, hold the brake (K)." or nil
    return answer("active", string.format("Runway 34, %.0f km", km), message, 2)
end
