-- Power: what the generators feed, and a start in the right order.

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

local dark_s = 0

function step(ctx)
    local p = ctx.player
    if down(p) then
        return finish("lost", "Aircraft lost", "Stay on the ground for this one. Fly again.")
    end

    if stage == 0 and p.power_source ~= "main" then
        stage = 1
        dark_s = ctx.time_s
    elseif stage == 1 and ctx.time_s - dark_s > 6 then
        stage = 2
    elseif stage == 2 and p.power_source == "main" then
        stage = 3
    elseif stage == 3 and not p.engine_running then
        stage = 4
    elseif stage == 4 and p.engine_running and p.generator_power then
        stage = 5
    end

    if stage == 0 then
        return say("1/4  Switch the generators off",
            "Hold Alt for the pointer and click the generator switch. A jet with two engines has two of them.")
    elseif stage == 1 then
        if p.generator_power then
            return say("Look around",
                "Nothing went dark: this jet has a second supply, and it took over at once.")
        end
        return say("Look around",
            "What is left feeds only what you need to get home. The radar and most screens are dark.")
    elseif stage == 2 then
        return say("2/4  Generators on again",
            "Click the generator switches back. If one stays off, the reset switch beside it brings it back.")
    elseif stage == 3 then
        return say("3/4  Shut the engines down",
            "Throttle to idle (Ctrl), then close the fuel cutoff of each engine.")
    elseif stage == 4 then
        return say("4/4  Start again",
            "Starter first, and fuel only once the engine turns. I does the next step of the list for you.")
    end
    return finish("won", "Everything runs",
        string.format("Dark and back again in %.0f s.", ctx.time_s))
end
