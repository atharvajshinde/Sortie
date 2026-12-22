-- Mission 02: Owens Valley Intercept (Takeoff -> Splash Bandit 1 -> RTB & Land)

local stage = 0 -- 0: scramble takeoff, 1: destroy bandit 1, 2: RTB & land, 3: won

function init()
    stage = 0
end

function step(ctx)
    local p = ctx.player

    if p.crashed or p.destroyed then
        return {
            status = "lost",
            objective = "VIPER 1 DOWN",
            message = "YOUR AIRCRAFT WAS LOST IN COMBAT - PRESS RESTART TO RETRY.",
            waypoint_idx = 2,
            completed_stages = stage,
        }
    end

    if stage == 0 then
        if (not p.on_ground) and p.agl_m >= 100.0 then
            stage = 1
        else
            return {
                status = "active",
                objective = "1/3 SCRAMBLE TAKEOFF FROM SIERRA AFB RWY 34",
                message = "FULL AFTERBURNER (SHIFT), GEAR UP (G), MASTER ARM ON (N).",
                waypoint_idx = 1,
                completed_stages = 0,
            }
        end
    end

    if stage == 1 then
        if ctx.enemies_alive == 0 then
            stage = 2
        else
            local km = (ctx.bandit_dist_m >= 0) and (ctx.bandit_dist_m / 1000.0) or 0.0
            return {
                status = "active",
                objective = string.format("2/3 INTERCEPT & DESTROY BANDIT 1 (%.1f KM)", km),
                message = "TAB LOCK | M MODE (EEGS/AIM-9) | SPACE GUN | ENTER AIM-9 | X FLARE.",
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
                objective = string.format("3/3 BANDIT SPLASHED! RTB & LAND ON RWY 34 (%.1f KM)", km),
                message = "GOOD KILL! FOLLOW RWY34 STEERPOINT HOME AND LAND SAFELY.",
                waypoint_idx = 2,
                completed_stages = 2,
            }
        end
    end

    return {
        status = "won",
        objective = "INTERCEPT SORTIE ACCOMPLISHED",
        message = string.format(
            "BANDIT DESTROYED (%d KILL, %d HITS) AND SAFE RECOVERY IN %.0f S.",
            p.kills,
            p.hits,
            ctx.time_s
        ),
        waypoint_idx = 2,
        completed_stages = 3,
    }
end
