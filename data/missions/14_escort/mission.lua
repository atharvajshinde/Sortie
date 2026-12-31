-- Bring them home: two damaged jets, and whoever hunts them.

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

-- The jets are home this near to the base, over the ground.
local HOME_M = 2000
-- The second pair comes when they have this far to go.
local AMBUSH_M = 12000

function step(ctx)
    local p, e = ctx.player, ctx.escorted
    if down(p) then
        return finish("lost", "Viper 1 down", string.format("%d of 2 damaged jets were still flying.", e.alive))
    end
    if e.alive == 0 then
        return finish("lost", "Vipers 5 and 6 are lost", "Get between them and the bandits sooner.")
    end
    if e.dist_m < HOME_M then
        return finish("won", "They are home",
            string.format("%d of 2 damaged jets are back, %d bandits down by you.", e.alive, p.kills))
    end

    local second = ctx.groups[1] ~= nil or e.dist_m < AMBUSH_M
    stage = second and 1 or 0
    local goal = string.format("Protect Vipers 5 and 6, %d left, %.0f km to go", e.alive, e.dist_m / 1000)
    local update
    if ctx.enemies_alive > 0 then
        local text = second and "Two more come over the mountains in the east." or "Two bandits are behind them. Go and meet them."
        update = say(goal, text, second and 2 or 1)
    else
        update = say(goal, "The sky is clear for now. Stay with them.", 2)
    end
    if second then
        update.deploy = 1
    end
    return update
end
