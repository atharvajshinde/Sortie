-- Under the radar: sink a warship that defends itself.

-- The same figures as in the simulation (ship_defence.rs).
local HIDDEN_BELOW_M = 40
local SEEN_FROM_M = 4000
local RADAR_M = 22000
local GUNS_M = 1500
local LIMIT_S = 720

local function answer(status, objective, message)
    return {
        status = status,
        objective = objective,
        message = message,
        waypoint_idx = 1,
        completed_stages = 0,
    }
end

local function clock(s)
    s = math.max(s, 0)
    return string.format("%d:%02d", s // 60, math.floor(s % 60))
end

function step(ctx)
    local p, ship = ctx.player, ctx.ships[1]
    if p.crashed or p.destroyed then
        return answer("lost", "Viper 1 down", "Come in lower, and climb only for the attack.")
    end
    if ship.sunk then
        return answer("won", "Warship sinking", string.format("It took you %s.", clock(ctx.time_s)))
    end
    if ctx.time_s > LIMIT_S then
        return answer("lost", "Out of time", string.format("The warship still has %.0f %% of its strength.", ship.health * 100))
    end

    local message
    if p.missiles_inbound > 0 then
        message = "Missile! Chaff, turn across it, and get down to the water."
    elseif ship.dist_m > RADAR_M then
        message = string.format("Go down below %d m before 22 km. There its radar begins.", HIDDEN_BELOW_M)
    elseif ship.dist_m > SEEN_FROM_M and p.alt_m > HIDDEN_BELOW_M then
        message = string.format("It sees you. Below %d m it does not.", HIDDEN_BELOW_M)
    elseif ship.dist_m > SEEN_FROM_M then
        message = "It does not see you. Stay fast and low."
    elseif ship.dist_m > GUNS_M then
        message = "It sees you now, and needs 8 s to fire. Full throttle, up to 150 m, and drop both bombs."
    else
        message = "In reach of its guns. Keep turning."
    end
    return answer("active", string.format("Sink the warship, %.1f km, %s left", ship.dist_m / 1000,
        clock(LIMIT_S - ctx.time_s)), message)
end
