-- Missile defence: outlive two heat seekers.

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

local escaped = 0
local inbound = 0

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Shot down", "Flares first, then throttle back and turn hard across its path. Fly again.")
    end

    -- A missile that no longer follows the jet has been beaten.
    if p.missiles_inbound < inbound then
        escaped = escaped + inbound - p.missiles_inbound
    end
    inbound = p.missiles_inbound
    stage = math.min(escaped, 2)

    if stage >= 2 and inbound == 0 then
        return finish("won", "Missile defence complete",
            string.format("%d missiles beaten, %d flares left.", escaped, p.flares))
    end
    -- A missile that lost its way without following the jet counts for nobody.
    if ctx.groups[1] and ctx.enemies_alive > 0 and ctx.enemy_missiles == 0 then
        return finish("won", "Missile defence complete", "The enemies have no missiles left.")
    end
    if ctx.groups[1] and ctx.enemies_alive == 0 then
        return finish("won", "Both bandits down", "You shot them down instead. That works too.")
    end
    if inbound > 0 then
        return say("Missile in the air",
            "X drops a flare: three or four. Throttle back (Ctrl) and turn hard across its path.")
    end
    local answer = say(string.format("Survive two missiles, %d of 2", stage),
        "Watch the RWR and the sky. Stay out of afterburner: a hot engine is easy to find.")
    -- The second one comes when the first has shot, or is gone.
    if stage >= 1 or ctx.enemies_alive == 0 then
        answer.deploy = 1
    end
    return answer
end
