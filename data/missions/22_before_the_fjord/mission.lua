-- Before the fjord: sink the warship while it is still in open water.

local function answer(status, objective, message)
    return {
        status = status,
        objective = objective,
        message = message,
        waypoint_idx = 1,
        completed_stages = 0,
    }
end

function step(ctx)
    local p, warship = ctx.player, ctx.ships[1]
    if p.crashed or p.destroyed then
        return answer("lost", "Viper 1 down", "Let Viper 2 keep the fighters busy, then dive.")
    end
    for i = 2, #ctx.ships do
        if ctx.ships[i].sunk then
            return answer("lost", ctx.ships[i].name .. " sunk", "It had nothing to do with the war. The grey ship is the target.")
        end
    end
    if warship.sunk then
        return answer("won", "Warship sinking", string.format("%.1f km short of the fjord, after %.0f s, %d kills in the air.",
            warship.to_go_m / 1000, ctx.time_s, p.kills))
    end
    if warship.to_go_m <= 0 then
        return answer("lost", "It is in the fjord", string.format("The warship came through with %.0f %% of its strength.", warship.health * 100))
    end

    local message
    if warship.dist_m > 12000 then
        message = "The diamond moves with the ship. It does not shoot, the two fighters over it do."
    elseif warship.health > 0.99 then
        message = "Dive along the ship, not across it, and aim ahead of the bow: it sails 80 m while a bomb falls."
    else
        message = "It burns. One more bomb, or the gun: about 200 hits sink it now."
    end
    return answer("active", string.format("Sink the warship, %.1f km. %.1f km to the fjord", warship.dist_m / 1000,
        warship.to_go_m / 1000), message)
end
