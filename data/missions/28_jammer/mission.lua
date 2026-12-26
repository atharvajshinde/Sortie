-- Jammer and dispenser: what protects the jet by itself.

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

local inbound = 0
local escaped = 0

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Shot down", "The jammer hides you only from afar. Turn across the path of the missile as well. Fly again.")
    end

    if p.missiles_inbound < inbound then
        escaped = escaped + inbound - p.missiles_inbound
    end
    inbound = p.missiles_inbound

    if stage == 0 and (p.jammer == "ready" or p.jammer == "none") then
        stage = 1
    end
    if stage == 1 and p.dispenser_automatic then
        stage = 2
    end
    if stage == 2 and ctx.groups[1] then
        if ctx.enemies_alive == 0 then
            return finish("won", "Both bandits down", "You shot them down instead. That works too.")
        end
        if ctx.enemies_total > 0 and ctx.enemy_missiles == 0 then
            return finish("won", "Nothing left to throw at you",
                string.format("%d missiles followed you, and none arrived.", escaped))
        end
    end

    if stage == 0 then
        return say("1/3  Switch the jammer on",
            "Give the jammer power and set it to AUTO. It needs half a minute to warm up, so do this before the fight.")
    elseif stage == 1 then
        return say("2/3  Dispenser to automatic",
            "Set the dispenser to AUTO. It throws chaff and flares by itself when a missile comes.")
    end
    local answer = say("3/3  Outlive two radar missiles",
        "Fly on towards them. When a missile comes, turn until it is on your wing tip and let the dispenser work.")
    answer.deploy = 1
    return answer
end
