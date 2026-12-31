-- Below the ridges: along a fjord to the depot at its head, under the radar.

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

-- The radar sees a jet above this height over the sea for longer than this.
local SEEN_ABOVE_M = 700
local SEEN_AFTER_S = 8
-- After this the trucks have left with what the depot held.
local LIMIT_S = 720
-- So many of the targets must burn.
local WANTED = 4

local seen_s = 0
local last_s = 0
local alarm = false

local function clock(s)
    s = math.max(s, 0)
    return string.format("%d:%02d", s // 60, math.floor(s % 60))
end

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Viper 1 down", "Turn before the walls do, and climb out of every dive early.")
    end
    local dt = ctx.time_s - last_s
    last_s = ctx.time_s

    local wrecked = ctx.ground.total - ctx.ground.alive
    local depot = ctx.waypoints[3].horiz_dist_m
    if stage == 0 and ctx.waypoints[1].horiz_dist_m < 3500 then
        stage = 1
    end
    if stage <= 1 and ctx.waypoints[2].horiz_dist_m < 3500 then
        stage = 2
    end
    if stage < 3 and wrecked >= WANTED then
        stage = 3
    end
    if stage == 3 and ctx.waypoints[4].horiz_dist_m < 4000 then
        return finish("won", "The depot is burning",
            string.format("%d of %d targets in %.0f s. %s", wrecked, ctx.ground.total, ctx.time_s,
                alarm and "They saw you come." or "They never saw you."))
    end
    if stage < 3 and ctx.time_s > LIMIT_S then
        return finish("lost", "The trucks are gone",
            string.format("%d of %d targets destroyed in time. Stay fast between the walls.", wrecked, WANTED))
    end

    if not alarm and p.alt_m > SEEN_ABOVE_M then
        seen_s = seen_s + dt
        alarm = seen_s > SEEN_AFTER_S
    end

    local message
    if alarm then
        message = "Their radar has you. Two fighters are on the way."
        if ctx.enemies_alive == 0 and ctx.groups[1] then
            message = "Their fighters are down. The way is clear."
        end
    elseif p.alt_m > SEEN_ABOVE_M then
        message = string.format("Too high. The radar has you in %.0f s.", math.max(SEEN_AFTER_S - seen_s, 0))
    elseif stage < 2 then
        message = string.format("Stay below %d m, under the ridges. The radar sees what is above them.", SEEN_ABOVE_M)
    elseif stage == 2 then
        message = "Climb only for the attack, and leave at once."
    else
        message = "Out by the south fjord, and home."
    end

    local answer
    if stage < 2 then
        answer = say(string.format("1/3  Follow the fjord, %.1f km to the depot, %s left", depot / 1000,
            clock(LIMIT_S - ctx.time_s)), message, stage + 1)
    elseif stage == 2 then
        answer = say(string.format("2/3  Destroy the depot, %d of %d, %s left", wrecked, WANTED,
            clock(LIMIT_S - ctx.time_s)), message, 3)
    else
        answer = say(string.format("3/3  Leave by the south fjord, %.1f km", ctx.waypoints[4].horiz_dist_m / 1000),
            message, 4)
    end
    if alarm then
        answer.deploy = 1
    end
    return answer
end
