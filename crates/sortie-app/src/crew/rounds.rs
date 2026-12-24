//! What the people who do not look after the player's jet do all day.
//!
//! Places are runway space of `sortie_core::airfield`: metres to the right of
//! the runway and along it. A facing is degrees clockwise from the runway's
//! heading, so 90 is away from the runway and -90 towards it. The order
//! matters: Potato shows the first two, Medium the first eight.

use sortie_render::people::Look;
use sortie_render::people::motion::Act;

/// Somewhere to do something for a while. Between stops people walk straight.
#[derive(Debug, Clone, Copy)]
pub struct Stop {
    pub at_m: (f32, f32),
    pub turn_deg: f32,
    pub act: Act,
    pub for_s: f32,
}

/// Somebody and their stops, over and over.
#[derive(Debug)]
pub struct Round {
    pub look: Look,
    pub stops: &'static [Stop],
}

const fn stop(across: f32, along: f32, turn_deg: f32, act: Act, for_s: f32) -> Stop {
    Stop {
        at_m: (across, along),
        turn_deg,
        act,
        for_s,
    }
}

const fn round(look: Look, stops: &'static [Stop]) -> Round {
    Round { look, stops }
}

pub static ROUNDS: [Round; 16] = [
    // Round the nose of the jet next to the player's.
    round(
        Look::Mechanic,
        &[
            stop(180.5, -41.3, 180.0, Act::Reach, 13.0),
            stop(172.5, -41.0, -90.0, Act::Carry, 0.3),
            stop(171.5, -44.0, 90.0, Act::HandsOnHips, 7.0),
            stop(172.5, -47.0, 90.0, Act::Carry, 0.3),
            stop(180.5, -46.7, 0.0, Act::Kneel, 16.0),
            stop(172.5, -47.0, -90.0, Act::Walk, 0.1),
            stop(171.5, -44.0, 90.0, Act::Idle, 5.0),
            stop(172.5, -41.0, 90.0, Act::Walk, 0.1),
        ],
    ),
    round(
        Look::Technician,
        &[
            stop(180.0, 24.8, 180.0, Act::Kneel, 21.0),
            stop(172.0, 25.0, -90.0, Act::Walk, 0.1),
            stop(171.0, 21.0, 90.0, Act::Idle, 9.0),
            stop(172.0, 25.0, 90.0, Act::Walk, 0.1),
            stop(180.0, 24.8, 180.0, Act::Reach, 12.0),
        ],
    ),
    // Medium from here on.
    round(
        Look::Technician,
        &[
            stop(179.8, -63.2, 180.0, Act::Reach, 18.0),
            stop(172.0, -62.8, -90.0, Act::Walk, 0.1),
            stop(171.2, -66.0, 90.0, Act::HandsOnHips, 8.0),
            stop(172.0, -62.8, 90.0, Act::Walk, 0.1),
        ],
    ),
    round(
        Look::Loader,
        &[
            stop(209.0, 2.0, 160.0, Act::Talk, 7.0),
            stop(209.0, 2.0, 160.0, Act::Idle, 5.0),
        ],
    ),
    round(
        Look::Technician,
        &[
            stop(209.6, 0.6, -20.0, Act::HandsOnHips, 7.0),
            stop(209.6, 0.6, -20.0, Act::Talk, 5.0),
        ],
    ),
    round(
        Look::Guard,
        &[
            stop(441.0, 66.0, 90.0, Act::Ease, 40.0),
            stop(441.0, 78.0, 90.0, Act::Ease, 25.0),
        ],
    ),
    // Brings tools from the hangar to the flight line.
    round(
        Look::Mechanic,
        &[
            stop(216.0, -100.0, -90.0, Act::Carry, 2.0),
            stop(213.0, -88.0, 0.0, Act::Carry, 0.1),
            stop(199.5, -77.0, -90.0, Act::Carry, 0.1),
            stop(198.5, -76.5, -45.0, Act::Kneel, 15.0),
            stop(199.5, -77.0, 90.0, Act::Walk, 0.1),
            stop(213.0, -88.0, 180.0, Act::Walk, 0.1),
        ],
    ),
    round(
        Look::Loader,
        &[
            stop(202.3, -58.6, 90.0, Act::Kneel, 14.0),
            stop(203.4, -70.6, 90.0, Act::HandsOnHips, 9.0),
        ],
    ),
    // High from here on.
    round(
        Look::Mechanic,
        &[
            stop(180.2, 68.8, 180.0, Act::Reach, 16.0),
            stop(172.0, 69.2, -90.0, Act::Walk, 0.1),
            stop(171.0, 66.0, 90.0, Act::Idle, 9.0),
            stop(172.0, 69.2, 90.0, Act::Walk, 0.1),
            stop(180.2, 68.8, 180.0, Act::Kneel, 14.0),
        ],
    ),
    round(
        Look::Technician,
        &[
            stop(214.5, -125.0, 90.0, Act::HandsOnHips, 11.0),
            stop(214.5, -114.0, 45.0, Act::Idle, 8.0),
        ],
    ),
    // Between the buildings.
    round(
        Look::Technician,
        &[
            stop(293.0, -62.0, 0.0, Act::Idle, 3.0),
            stop(293.0, 12.0, 0.0, Act::Idle, 6.0),
        ],
    ),
    round(
        Look::CrewChief,
        &[
            stop(212.0, 86.0, 180.0, Act::Walk, 0.1),
            stop(210.5, 8.0, 180.0, Act::Idle, 6.0),
            stop(212.0, 86.0, 90.0, Act::Idle, 9.0),
        ],
    ),
    round(
        Look::Loader,
        &[
            stop(202.0, 11.2, 90.0, Act::Kneel, 18.0),
            stop(201.4, 14.5, 120.0, Act::HandsOnHips, 8.0),
        ],
    ),
    round(
        Look::Guard,
        &[
            stop(211.0, -140.0, -90.0, Act::Ease, 20.0),
            stop(211.0, -190.0, -90.0, Act::Ease, 20.0),
        ],
    ),
    round(
        Look::Mechanic,
        &[
            stop(343.0, -45.0, 0.0, Act::Idle, 5.0),
            stop(343.0, 25.0, 0.0, Act::Idle, 5.0),
        ],
    ),
    round(
        Look::Technician,
        &[
            stop(212.5, 176.0, 90.0, Act::Idle, 8.0),
            stop(212.5, 150.0, 90.0, Act::HandsOnHips, 8.0),
        ],
    ),
];
