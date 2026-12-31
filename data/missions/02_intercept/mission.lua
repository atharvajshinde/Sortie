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
            objective = "Viper 1 down",
            message = "Your aircraft was lost in combat. Choose Fly again to retry.",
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
                objective = "1/3  Scramble from runway 34",
                message = "Full afterburner (Shift), gear up (G), master arm on (N).",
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
                objective = string.format("2/3  Intercept and destroy Bandit 1, %.1f km", km),
                message = "Tab locks target, M switches weapon. LMB or Space fires gun, RMB or Enter launches AIM-9, X drops flares.",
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
                objective = string.format("3/3  Bandit down. Return and land on runway 34, %.1f km", km),
                message = "Good kill. Follow the runway steerpoint home and land.",
                waypoint_idx = 2,
                completed_stages = 2,
            }
        end
    end

    return {
        status = "won",
        objective = "Intercept complete",
        message = string.format(
            "Bandit destroyed (%d kill, %d hits) and safe recovery in %.0f s.",
            p.kills,
            p.hits,
            ctx.time_s
        ),
        waypoint_idx = 2,
        completed_stages = 3,
    }
end
