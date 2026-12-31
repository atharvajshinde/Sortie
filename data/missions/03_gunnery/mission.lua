-- Gunnery: two unarmed drones, one after the other, gun only.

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

local missiles = nil

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "Break off before you are closer than 200 m. Fly again.")
    end
    missiles = missiles or p.aim9_count
    if p.aim9_count < missiles then
        return finish("lost", "That was a missile", "This flight is for the gun. Fly again.")
    end

    local drones_down = ctx.enemies_total - ctx.enemies_alive
    if stage == 0 and drones_down >= 1 then
        stage = 1
    end
    if stage == 1 and drones_down >= 2 then
        stage = 2
    end
    if stage < 2 and p.gun_rounds == 0 then
        return finish("lost", "Drum empty", "The drum holds five seconds of fire. Shoot in short bursts.")
    end

    local km = math.max(ctx.bandit_dist_m, 0) / 1000
    if stage == 0 then
        return say(string.format("1/2  Shoot down the first drone, %.1f km", km),
            "Target is locked in GUN mode. Get within 600 m, put the gun cross on the aim ring, LMB or Space fires.", 1)
    elseif stage == 1 then
        local answer = say(string.format("2/2  Shoot down the second drone, %.1f km", km),
            "Tab locks the second drone. Fly inside its turn, put the gun cross on the aim ring, LMB or Space fires.", 2)
        answer.deploy = 1
        return answer
    end
    return finish("won", "Gunnery complete",
        string.format("Two drones, %d hits, %d rounds left.", p.hits, p.gun_rounds))
end
