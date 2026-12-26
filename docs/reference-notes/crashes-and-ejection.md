# Crashes, ditching and ejection

What Sortie's crash model rests on. Every size without a source below is an estimate, and is marked so beside its constant.

## Landing gear

MIL-A-8862 asks land-based jets to bear a sink rate of 10 ft/s (3.05 m/s) at landing weight. Legs hold more than the design figure before
they fold. Sortie lets them fold from 5.5 m/s, and from 7.5 m/s on the F/A-18C, which is built for carrier decks.

## The hull on the ground

- Each model has about 17 points that stand out farthest. Points in the ground get a push along its normal and friction against
  the slide. Friction is higher on soft ground, and higher again for a wreck.
- Damage counts two things: the speed of the blow, and the energy rubbed off for each kilogram.
- A slide from 70 m/s holds 2.45 kJ/kg. Sortie's limit of 12 kJ/kg is an estimate.

## Water

Water pushes on every box of the hull with its own density, so a jet stops within a few hundred metres. At speed the bow rides up. An engine that
takes in water stops. Fighters have few sealed spaces, so they sink soon; no measured time was found.

## The seat

The ACES II is the seat of the F-15, F-16 and F-22. Its makers publish that it works from zero height and zero speed up to 600 knots, and a
table of the height it needs by pitch, bank, speed and sink rate (copies at ejectionsite.com and acesiitech.com). Sortie fits one formula to it:

`height = 45.7 m x roll share + sink rate x (0.54 s + 0.0025 s x speed in m/s + 0.40 s x nose-down share)`

| Pitch, bank | Speed | Sink rate | Published |
|---|---|---|---|
| 0, 60 degrees | 120 knots | 0 | 0 ft |
| 0, 180 | 150 knots | 0 | 150 ft |
| 0, 0 | 150 knots | 10,000 ft/min | 116 ft |
| -60, 0 | 200 knots | along the nose | 335 ft |
| -30, 0 | 450 knots | along the nose | 497 ft |
| -60, 60 | 200 knots | along the nose | 361 ft |
| -45, 180 | 250 knots | along the nose | 467 ft |

What is seen after the handle is pulled follows the published times of the ACES II (ejectionsite.com, "ACES II technical data"), in seconds after
the seat fires:

| Speed | Drogue | Parachute fired | Seat lets go | Parachute full |
|---|---|---|---|---|
| Below 250 knots | none | 0.20 | 0.45 | 1.8 |
| Faster | 0.17 | 1.17 | 1.42 | 2.8 |

Above 15,000 ft the seat waits under its drogue. The parachute, 8.5 m wide when flat, sinks at 6.4 m/s: no source for either was found, so both are
estimates, as are all masses and drags.

Also estimates, because no source gave figures: how fast the seat tips off its rails and is steered upright, how quickly the drogue pulls it
round, how the pilot swings under the parachute, and that the survival kit drops on its line a few seconds after the parachute is full. The
shape of the parachute is that of a flat round one with 28 gores, like the C-9: a streamer first, then a bulb that fills from the top, a little
too wide for a moment, then breathing. How long each step takes follows from the table above.

The formula of the height is within 10% of each row (`ejection.rs`). The F/A-18C and F-35A have Martin-Baker seats of the same class; that they need the same height
is an estimate.
