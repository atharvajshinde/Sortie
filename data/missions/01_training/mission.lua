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
            objective = "Aircraft lost",
            message = "Aircraft destroyed. Check approach speed and terrain clearance.",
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
                objective = "1/3  Take off from runway 34 and climb above 120 m",
                message = "Throttle up (Shift), rotate at 150 kt, gear up (G).",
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
                objective = string.format("2/3  Fly to the Owens North gate, %.1f km", km),
                message = "Follow the yellow diamond up the Owens Valley. A yellow arrow means: turn that way.",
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
                objective = string.format("3/3  Return and land on runway 34, %.1f km", km),
                message = "Gear down (G), touch down below 160 kt, hold the brake (K) to stop.",
                waypoint_idx = 2,
                completed_stages = 2,
            }
        end
    end

    return {
        status = "won",
        objective = "Training sortie complete",
        message = string.format("Clean takeoff, circuit and landing in %.0f s.", ctx.time_s),
        waypoint_idx = 2,
        completed_stages = 3,
    }
end
