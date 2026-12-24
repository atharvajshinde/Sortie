# Radar plan: echo, stealth and chaff

How far a radar sees a jet, why the F-22A and F-35A are hard to find, and what chaff does.

Status: 2026-12-24. Stages 1 and 2 are built (D-721 to D-727). Stage 3 is not started.

## 1. The rule

- A jet has a radar cross section for its nose, side and tail, in `radar_echo` of its `stores.ron`. Directions between are blended
  in decibels, so there are no jumps.
- A radar sees a target up to 35 km x (echo / 1 m²)^(1/4), and never farther than 35 km. The fourth root is the radar equation.
- The F-16C, F-15C, F/A-18C and XF-15 name no echo. They are above 1 m² from every side, so they are seen from 35 km as before.
- Open bay doors add 0.5 m² from every side.

| Seen by a fighter's radar from | ahead | the side | behind | doors open |
|---|---|---|---|---|
| F-22A | 3.5 km | 13.2 km | 9.3 km | 29 km or more |
| F-35A | 6.2 km | 16.6 km | 13.2 km | 29 km or more |
| the others | 35 km | 35 km | 35 km | no bays |

These are figures of the game. "A metal marble" and "a metal golf ball" are how the US Air Force described the two noses, as
[StrategyPage reported in 2005](https://www.strategypage.com/htmw/htairfo/articles/20051125.aspx). 0.0001 and 0.001 m² are the
figures usually given for them, and are not official. Side, tail and doors are guesses.

## 2. What follows from it

- **Eyes and heat seekers do not care.** Computer pilots still see 6 km, and an AIM-9 locks as before.
- **An AIM-120 against a stealthy jet** needs the radar of the jet that fired it for longer, because its own seeker finds the
  target only close in. If that jet loses the target first, the missile flies to where the target was heading.
- **The radar warning receiver** still hears a radar that does not see you, but shows it as searching, not tracking.
- **Chaff** stays behind in the wind. A seeker tells it from a jet by speed, so it works only for a jet that flies across the
  missile's path (under 90 m/s towards it or away) and only while the cloud is within 300 m of the jet. `X` releases a flare and a
  bundle of chaff together, as the button in the cockpit has always been labelled.

Measured in the tests, 40 AIM-120s at a jet above the missile that keeps exactly across its path and drops a bundle every 0.5 s:
10 hit. Without chaff 40 hit, and flying straight at them with chaff 40 hit.

## 3. Not built

1. A radar for each jet, with its own range and scan. Today all jets have the same one.
2. Radar modes, jamming, and radars on the ground.
3. External stores do not raise the echo. No stealthy jet in the game carries any.
4. Chaff cannot be seen. Real chaff is hardly visible either.
