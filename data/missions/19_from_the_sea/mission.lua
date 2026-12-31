-- From the sea: take off and stop the raiders before one reaches the runway.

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

-- A raider this near to the runway drops its bombs.
local BOMBS_M = 2500
-- The second pair comes this long after the first.
local SECOND_S = 100

function step(ctx)
    local p, raid = ctx.player, ctx.escorted
    local shot = raid.total - raid.alive
    if raid.first_m and raid.first_m < BOMBS_M then
        return finish("lost", "The runway is hit", string.format("%d of 4 raiders shot down. Take off sooner and meet them over the water.", shot))
    end
    if down(p) then
        return finish("lost", "Viper 1 down", string.format("%d of 4 raiders shot down.", shot))
    end

    local second = ctx.groups[1] ~= nil or ctx.time_s > SECOND_S or raid.alive == 0
    if ctx.groups[1] and raid.alive == 0 then
        return finish("won", "Nothing came through",
            string.format("Four raiders stopped in %.0f s, %d kills of your own.", ctx.time_s, p.kills))
    end
    stage = second and 1 or 0

    local message
    if p.on_ground then
        message = "Full throttle, and pull at 80 m/s. Viper 2 is already up."
    elseif second and shot < 2 then
        message = "A second pair comes in from the south-west."
    else
        message = "Go for the raiders, not for their escort."
    end
    local goal = string.format("Stop four raiders, %d of 4", shot)
    if raid.first_m then
        goal = string.format("%s, first one %.1f km from the base", goal, raid.first_m / 1000)
    end
    -- The diamond shows the side from which the nearest pair comes.
    local answer = say(goal, message, second and shot >= 2 and 2 or 1)
    if second then
        answer.deploy = 1
    end
    return answer
end
