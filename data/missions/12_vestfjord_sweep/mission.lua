-- Sweep over the Vestfjord: three points, each cleared before the next.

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

local NAMES = { "east", "west", "north" }
local seen = false

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Viper 1 down", string.format("%d of 3 points cleared.", stage))
    end

    local wp = ctx.waypoints[stage + 1]
    seen = seen or wp.horiz_dist_m < 3500
    local group = ctx.groups[stage]
    if seen and group and group.alive == 0 then
        stage = stage + 1
        seen = false
        if stage == 3 then
            return finish("won", "The Vestfjord is clear",
                string.format("Three points in %.0f s, %d kills of your own.", ctx.time_s, p.kills))
        end
        wp = ctx.waypoints[stage + 1]
    end

    local message = "Follow the yellow diamond. Viper 2 stays near you."
    if ctx.enemies_alive > 0 and ctx.bandit_dist_m < 12000 then
        message = string.format("Bandit at %.1f km.", ctx.bandit_dist_m / 1000)
    end
    local answer = say(string.format("%d/3  Clear the %s point, %.1f km", stage + 1, NAMES[stage + 1],
        wp.horiz_dist_m / 1000), message, stage + 1)
    answer.deploy = stage
    return answer
end
