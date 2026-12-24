-- The Lofoten wall: two pairs among the peaks, before the transports come.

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

-- The transports turn back if the sky is not clear by then.
local LIMIT_S = 540

local function clock(s)
    s = math.max(s, 0)
    return string.format("%d:%02d", s // 60, math.floor(s % 60))
end

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Viper 1 down", string.format("%d of 2 pairs were beaten.", stage))
    end
    local group = ctx.groups[stage]
    if group and group.alive == 0 then
        stage = stage + 1
        if stage == 2 then
            return finish("won", "The wall is clear",
                string.format("The transports can come. %.0f s, %d kills of your own.", ctx.time_s, p.kills))
        end
    end
    if ctx.time_s > LIMIT_S then
        return finish("lost", "The transports turned back", string.format("%d of 2 pairs were beaten in time.", stage))
    end

    local wp = ctx.waypoints[stage + 1]
    local message = "Rock stops radar and missiles. Use the peaks, they will."
    if ctx.enemies_alive > 0 and ctx.bandit_dist_m < 12000 then
        message = string.format("Bandit at %.1f km. Viper 2 is with you.", ctx.bandit_dist_m / 1000)
    end
    local side = stage == 0 and "over the islands" or "on the sea side"
    local answer = say(string.format("%d/2  Beat the pair %s, %.1f km, %s left", stage + 1, side,
        wp.horiz_dist_m / 1000, clock(LIMIT_S - ctx.time_s)), message, stage + 1)
    answer.deploy = stage
    return answer
end
