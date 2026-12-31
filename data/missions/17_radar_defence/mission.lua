-- Radar missile defence: outlive two AIM-120s.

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
        return finish("lost", "Shot down", "Turn until the missile is on your wing tip, go down, and only then drop chaff. Fly again.")
    end

    -- A missile that no longer follows the jet has been beaten.
    if p.missiles_inbound < inbound then
        escaped = escaped + inbound - p.missiles_inbound
    end
    inbound = p.missiles_inbound
    stage = math.min(escaped, 2)

    if stage >= 2 and inbound == 0 then
        return finish("won", "Radar missile defence complete",
            string.format("%d missiles beaten, %d bundles of chaff left.", escaped, p.flares))
    end
    -- A missile that lost its way without following the jet counts for nobody.
    if ctx.groups[1] and ctx.enemies_alive > 0 and ctx.enemy_missiles == 0 then
        return finish("won", "Radar missile defence complete", "The enemies have no missiles left.")
    end
    if ctx.groups[1] and ctx.enemies_alive == 0 then
        return finish("won", "Both bandits down", "You shot them down instead. That works too.")
    end
    if inbound > 0 then
        return say("Missile in the air",
            "When the RWR shows it, turn until it is on your wing tip and dive a little. Then X, once a second: chaff only works while you fly across its path.")
    end
    local answer = say(string.format("Survive two missiles, %d of 2", stage),
        "Fly on towards them. An AIM-120 turns its own radar on in the last 12 km, and then the RWR hears it.")
    -- The second one comes when the first has shot, or is gone.
    if stage >= 1 or ctx.enemies_alive == 0 then
        answer.deploy = 1
    end
    return answer
end
