# Airframe flex plan

Wings bend, fins shiver and fasteners work in their holes when a jet is flown hard, and the metal is heard doing it.

Status: 2026-12-23. Built (D-481 to D-485). Strength and sound still to be judged by a player.

## 1. What happens on a real jet

- Lift bends a wing up, most at the tip. A push bends it down. On the ground it hangs by its own weight.
- At the start of a roll the two wings bend opposite ways: the one that goes up carries more.
- A swept wing twists its leading edge down as it bends up.
- After a sudden change the wing swings past and rings at a few hertz. Buffet and rough air keep it ringing; twin fins
  in the wake of the forebody shake hardest.
- Riveted and bolted joints slip a little as the load changes. That is what clinks and creaks: the sound follows the
  *change* of load, not the load.

## 2. What to build

| Part | Where | How |
|---|---|---|
| Motion | `sortie-app/src/flexing.rs` | Damped springs per jet for each wing, tailplane and fin, driven by the flight model's own G, roll acceleration, surfaces and airspeed. For drawing and sound only: the flight does not change |
| Outside | `sortie-render/src/flex.rs`, `bones.vert` | The vertex shader bends finished vertices, so flaps, missiles, pylons, shadows and lights follow. No new geometry, no new draw |
| Cockpit | `loose.vert`, `cockpit.rs` | Screw and rivet heads slide in their holes the way the load pushes them and chatter in buffet; the canopy frame sags and sways |
| Sound | `sortie-audio/src/frame_voice.rs` | Struck-metal modes: pings of screws that bounce, clanks of panels, stick-slip groans, from the side that works |

## 3. Limits

- All tiers, Potato included: a few multiplications per vertex.
- Gentle flying is silent and straight.
- Nothing is heard from a fly-by or free camera; from the chase view it is faint.
- How far everything moves is an estimate, made to be seen. No public figure for tip deflection was used.
- Low quality's cockpit has painted screws, which cannot move; its canopy frame does.
- The cockpit view does not draw the player's own wings, so their bending shows from outside only.
