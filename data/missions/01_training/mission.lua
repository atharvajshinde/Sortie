-- Mission 01: Sierra Range Training Sortie (Takeoff -> North Gate -> Landing)

local stage = 0 -- 0: takeoff, 1: reach gate 1, 2: return & land on RWY 34, 3: won

function init()
    stage = 0
end

function step(ctx)
    local p = ctx.player

    if p.crashed or p.destroyed then
        return {
            status = "lost",
            objective = "AIRCRAFT LOST",
            message = "AIRCRAFT DESTROYED - REVIEW APPROACH SPEED AND TERRAIN CLEARANCE.",
            waypoint_idx = 2,
            completed_stages = stage,
        }
    end

    if stage == 0 then
        if (not p.on_ground) and p.agl_m >= 120.0 then
            stage = 1
        else
            return {
                status = "active",
                objective = "1/3 TAKE OFF FROM SIERRA AFB RWY 34 (CLIMB > 120 M AGL)",
                message = "ADVANCE THROTTLE (SHIFT), ROTATE AT 150 KT, RETRACT GEAR (G).",
                waypoint_idx = 1,
                completed_stages = 0,
            }
        end
    end

    if stage == 1 then
        local wp1 = ctx.waypoints[1]
        if wp1 and wp1.horiz_dist_m <= 1000.0 then
            stage = 2
        else
            local km = wp1 and (wp1.horiz_dist_m / 1000.0) or 0.0
            return {
                status = "active",
                objective = string.format("2/3 FLY TO OWENS NORTH GATE (%.1f KM)", km),
                message = "FOLLOW STEERPOINT DIAMOND UP OWENS VALLEY.",
                waypoint_idx = 1,
                completed_stages = 1,
            }
        end
    end

    if stage == 2 then
        if p.on_ground and p.ground_speed_mps < 20.0 and ctx.runway.dist_m <= 1650.0 then
            stage = 3
        else
            local km = ctx.runway.dist_m / 1000.0
            return {
                status = "active",
                objective = string.format("3/3 RETURN AND LAND ON RWY 34 (%.1f KM)", km),
                message = "LOWER GEAR (G), TOUCH DOWN BELOW 160 KT, HOLD BRAKE (K) TO STOP.",
                waypoint_idx = 2,
                completed_stages = 2,
            }
        end
    end

    return {
        status = "won",
        objective = "TRAINING SORTIE COMPLETE",
        message = string.format("CLEAN TAKEOFF, CIRCUIT AND LANDING IN %.0f S.", ctx.time_s),
        waypoint_idx = 2,
        completed_stages = 3,
    }
end
