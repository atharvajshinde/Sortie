# Network architecture: design notes

**Scope.** This note specifies Sortie's own multiplayer architecture:
- **Topology and authority:** dedicated or listen server, server-authoritative simulation, and why lockstep and peer-to-peer are rejected.
- **Transport:** UDP datagrams with Sortie's own packet header, acknowledgement and reliability layer, message channels, fragmentation, connection handshake, timeouts and disconnect.
- **Protocol content:** the message set, the snapshot model (rates, quantisation, delta compression, relevance) and versioning.
- **Client side:** prediction and reconciliation of the player's own aircraft, interpolation and extrapolation of everyone else, error smoothing, clock synchronisation.
- **Combat:** server-side, lag-compensated hit registration for deterministic projectiles.
- **Engineering:** bandwidth budget, security posture, the test harness, and how all of this maps onto `sortie-net` and the headless `sortie-sim`.

**Used by:** M6 and M7 (the sim API must already have the hooks listed in §13.2), M9 (server session tapes feed gun-camera films), M10 (implementation and acceptance), M11 (server browser and settings UX).

**Status.** Built in `crates/sortie-net`. Where the code differs from this note, `docs/decisions.md` D-400 to D-407 says
how and why.

**Sources.** These notes are original, written from general, public game-networking literature listed in §15. No code or text from those sources is reproduced. Nothing from LAC's protocol is reused (CLAUDE.md §2, `docs/decisions.md` D-001); `lac-study.md` §2 and §8 are referred to only for what players valued and what went wrong. **(est.)** marks a number that M10 must measure and may change.

SI units internally (m, s, rad). Bit widths and byte counts are wire-format facts. Rates are in Hz; bandwidth is quoted in kbit/s and includes IPv4 and UDP headers (28 bytes per datagram) unless stated.

---

## 1. Goals and constraints

1. **Players and scale.** 2-player head-to-head up to 10+ humans per session, plus server-run AI aircraft to keep sessions populated (players valued always-busy servers, `lac-study.md` §2). Design point: **10 humans + 22 AI = 32 aircraft**, the same worst case `ballistics.md` §7.4 budgets for.
2. **Server hardware.** A headless **Raspberry Pi 4/5-class** machine must host the design point. That means one core for the simulation, a modest upstream link, no GPU, and no per-client work that scales worse than linearly.
3. **Simulation.** The server runs the same 120 Hz fixed-step `sortie-sim` as the client (PLAN §4.1). Every aircraft, AI pilot and projectile is simulated once, on the server.
4. **Bad connections.** Home Wi-Fi, mobile tethering and cross-continent routes: 20–300 ms round trip, ±30 ms jitter, 1–5 % bursty loss, occasional reordering and duplication. The game must stay smooth and fair here, and degrade (lower update rates, larger interpolation delay) rather than fail.
5. **Fairness.** Frame rate and machine speed confer no advantage (unlike a frame-coupled sim, `lac-study.md` §2). A modified client cannot teleport, claim damage, refill ammunition or fly faster than physics allows.
6. **No visible network artefacts in normal play.** No snapping, no backward jumps from reordered packets, no formation-flight collisions caused by stale positions (all of which LAC players lived with, `lac-study.md` §8).
7. **Small and dependency-light.** `std::net` UDP and our own framing (PLAN §2). No networking framework.

## 2. Topology and authority

**Decision: client/server, server-authoritative.** The server owns the world. Clients send **inputs and requests only**; the server simulates and replicates the results. The same server code runs in two forms:
- **Dedicated server** (`sortie-server` binary, headless, §13): the normal multiplayer host.
- **Listen server:** the server module running inside the game process, for the 2-player direct-connect mode that needs no separate server (`lac-study.md` §11 must-have 8). The host's own client talks to it through the in-memory transport (§14.1), so there is one code path. The host plays at zero latency; that is accepted for casual direct play and is the reason ranked or public play uses dedicated servers.

**Why not deterministic lockstep.** Lockstep advances only when every peer's input for a tick has arrived. Every player then feels the latency of the slowest link, one stalled player freezes the session, joining mid-game needs a full state transfer anyway, and any cross-platform floating-point divergence (x86_64 client, aarch64 Pi) is an unrecoverable desync. Every peer also holds the full state, so there is no defence against information or state cheats.

**Why not peer-to-peer (with or without rollback).** P2P needs N² links and NAT traversal for 10 players, has no referee for hits and damage, and rollback-style correction means re-simulating *all* aircraft and projectiles for the length of the worst latency every time a late input arrives. At 32 aircraft and ~2 000 projectiles that is unaffordable on the hardware we target. Rollback suits two-player fighting games with tiny state; a flight sim's state is large and its latency tolerance is comparatively high (aircraft are hundreds of metres apart and move predictably over 100 ms).

**What client/server costs us, and the fixes.** Inputs reach the server one half round trip late (fixed by predicting the player's own aircraft, §7). Other aircraft are seen in the past (fixed for gunnery by lag compensation, §9). Both fixes rely on the deterministic sim (PLAN §4.4) but neither requires bit-exactness between machines (§7.4).

## 3. Transport, packets and reliability

### 3.1 Datagrams and MTU
- **UDP only**, IPv4 and IPv6 (dual stack where available). Non-blocking `std::net::UdpSocket`, drained once per server tick.
- **Payload cap: 1 200 bytes.** The IPv6 minimum link MTU is 1 280 bytes; minus 40 (IPv6) and 8 (UDP) leaves 1 232, and the cap leaves margin for tunnels and VPNs. No path-MTU discovery and no reliance on IP fragmentation. Received datagrams over 1 200 bytes are dropped unread.
- **Encoding:** little-endian, bit-packed, written by a small hand-written `BitWriter`/`BitReader` pair with explicit widths. Not `serde`: we need per-field bit widths, quantisation and delta coding, and a wire format independent of Rust struct layout.

### 3.2 Packet header (connected packets)

| Field | Bits | Purpose |
|---|---|---|
| `kind` | 4 | connected payload, keep-alive, disconnect, or one of the handshake kinds (§4) |
| `flags` | 4 | reserved, must be zero (non-zero rejects the packet) |
| `session_tag` | 32 | from the handshake salts (§4.1); packets with the wrong tag are dropped before any further parsing |
| `seq` | 16 | this packet's sequence number |
| `ack` | 16 | newest sequence received from the peer |
| `ack_bits` | 32 | bit *i* set = packet `ack − 1 − i` was received |

13 bytes. Sequence numbers wrap; comparison uses serial-number arithmetic (a is newer than b if the signed 16-bit difference is positive). At 60 packets/s the space wraps every 18 min, far beyond any comparison window. The 32-packet ack field covers 1.07 s of the server's 30 Hz stream and 0.53 s of the client's 60 Hz stream, and every packet repeats it, so a single delivered packet acknowledges everything recent.

### 3.3 Messages and channels
A packet carries a sequence of **messages**, each tagged with its channel. Reliability belongs to messages, not packets:

| Channel | Delivery | Used for |
|---|---|---|
| `Control` | reliable, ordered | mission load, roster, spawn requests and replies, chat, disconnect reasons |
| `Events` | reliable, ordered, tick-stamped | spawn/despawn, fire start/stop, hits, damage, kills, objective and airfield state |
| `Snapshot` | unreliable, newest wins | world state, server → client (§6) |
| `Input` | unreliable, redundant | control commands, client → server (§5.2) |
| `Time` | unreliable | ping/pong clock samples (§10) |

Two reliable channels exist so a burst of chat or a large roster update cannot head-of-line block a kill event.

**Reliable send:** each reliable message gets a 16-bit message id per channel. The sender remembers which message ids went into which packet sequence. When a packet is acked, its messages are acked. An unacked message is included again in the next outgoing packet once `RTO = clamp(SRTT + 4·RTTVAR, 40 ms, 1 s)` has passed (§10 for SRTT/RTTVAR). Packets go out at 30–60 Hz anyway, so resending costs no extra datagrams.

**Reliable receive:** a window of 256 message ids per channel. Out-of-order messages are buffered and delivered strictly in order, exactly once; duplicates and ids outside the window are dropped. Send queues are capped (256 messages or 64 KiB per channel); overflowing a cap disconnects the peer, because a peer that has not acked for that long is gone.

**Fragmentation:** only reliable messages may exceed one packet. They are split into fragments of ≤ 1 024 bytes, at most 64 fragments (64 KiB per message), and reassembled before delivery. Snapshots never fragment; the relevance system (§6.5) keeps them under the cap.

### 3.4 Congestion behaviour
No TCP-style window; our traffic is rate-paced. The server keeps a per-client mode:
- **Good:** snapshots at 30 Hz.
- **Constrained:** snapshots at 15 Hz, entered when SRTT > 250 ms or loss > 5 % over the last 2 s. Return to good after 10 s of clean measurements; each relapse within 60 s doubles that wait (up to 60 s), so a marginal link does not oscillate.
- A per-client downstream budget (default 256 kbit/s, server-configurable) caps every snapshot; the relevance accumulator (§6.5) decides what is deferred.

## 4. Connection lifecycle and versioning

### 4.1 Handshake
1. **Client → `ConnectRequest`**: protocol version, a random 64-bit client salt, padding to 1 000 bytes. The padding makes the request larger than any reply, so the server cannot be used to amplify traffic towards a spoofed address.
2. **Server → `Challenge`**: a **challenge token** = keyed hash over (client address, port, client salt, a coarse server timestamp) using a secret generated at server start, plus a random 64-bit server salt. The server stores **nothing** at this stage, so request floods cannot exhaust memory.
3. **Client → `ChallengeResponse`** (padded to 1 000 bytes): the token, both salts, sim version, the **content manifest hash** (§4.3), player name, and optionally a password proof = keyed hash(password, token). The password itself never crosses the wire.
4. **Server → `Accepted`** (client index, server tick, tick and snapshot rates, mission id) or **`Rejected`** (reason code: protocol mismatch, content mismatch with the list of differing packs, server full, bad password, banned, token expired). Tokens older than 10 s are rejected.

From here on every packet carries `session_tag` = low 32 bits of (client salt XOR server salt). An off-path attacker who cannot see the handshake cannot inject packets into a session. On-path attackers are out of scope in v1 (§11).

Requests are retried every 250 ms; the client gives up after 5 s.

### 4.2 Session states and timeouts
`Connecting → Loading → Spectating ⇄ Flying → Disconnected`.
- **Loading:** after `Accepted`, the server sends `MissionLoad` on `Control` (§5.1). The client loads terrain and aircraft data, then sends `Ready`. The server keeps the slot for 30 s of loading (a Pi or an old laptop can be slow); keep-alives flow at 4 Hz both ways.
- **Timeout:** 5 s without any valid packet (configurable 3–15 s) disconnects. Snapshots and inputs flow continuously during play, so no extra keep-alive traffic is needed then.
- **Input starvation:** if no input has arrived for a flying player's tick, the server repeats the last input for up to 30 ticks (250 ms), then engages a wings-level autopilot until the timeout. The aircraft stays where every client sees it. There is no hand-over to combat AI (LAC's version of this flew the aircraft away, `lac-study.md` §8).
- **Disconnect:** a `Disconnect{reason}` packet sent 3 times unreliably (an acked goodbye is pointless). A player who leaves within 30 s of receiving damage has the kill credited to the last attacker.

### 4.3 Versioning
- **`PROTOCOL_VERSION: u16`**, bumped on any wire-format change. Mismatch: rejected at step 1 with both versions in the message.
- **`SIM_VERSION: u32`**, bumped on any change to simulation behaviour (step order, models, constants). A mismatch would not break authority but would make every prediction wrong, so it is rejected at step 3.
- **Content manifest hash:** a hash over the sorted list of (pack id, pack content hash) for everything the server's mission uses: aircraft data (`aircraft.ron`, hit volumes, weapon data), terrain bake, mission files. Pack hashes are the content hashes `sortie-tools bake` already writes (PLAN §6.3). Mismatch: rejected, naming the packs that differ.
- **No content download over the game protocol in v1.** Packs are installed like any other data. A separate HTTP-style download path can come later without touching this protocol.

## 5. Message set

### 5.1 Control and Events (reliable)

| Message | Dir | Channel | Content |
|---|---|---|---|
| `MissionLoad` | S→C | Control | mission id, terrain id, manifest, **session seed (u64)**, weather preset, time of day, rules |
| `Ready` | C→S | Control | loading finished |
| `Roster` | S→C | Control | players: index, name, side, slot, aircraft, score |
| `SpawnRequest` | C→S | Control | aircraft id, loadout, skin id, spawn point |
| `SpawnReply` | S→C | Control | accepted with net id, or refused with reason |
| `Chat` | both | Control | scope (all, side), UTF-8 text ≤ 200 bytes |
| `Spawn` / `Despawn` | S→C | Events | net id, kind, owner, aircraft id, loadout, skin; reason on despawn |
| `FireStart` / `FireStop` | S→C | Events | shooter net id, trigger group, tick, belt index |
| `Hit` | S→C | Events | tick, shooter, target, part id, round kind, impact point in target body frame (8 mm grid) |
| `Damage` | S→C | Events | tick, target, part id, new damage level, subsystem flags |
| `Kill` | S→C | Events | tick, victim, killer, assists, cause |
| `ObjectiveState` | S→C | Events | airfield/radar/ship damage, repair progress, mission variables published by Lua |

Hits within one tick for the same (shooter, target, part) are aggregated into one message with a count.

### 5.2 Input commands (client → server, unreliable)
The command for one tick, quantised **on the client before the client's own sim uses it**, so client and server simulate exactly the same input:

| Field | Bits | Note |
|---|---|---|
| pitch, roll, yaw | 3 × 12 | signed, step 1/2047 of full travel |
| throttle, airbrake/flap command | 2 × 10 | |
| trim targets (pitch, roll, yaw) | 3 × 10 | |
| left/right brake | 2 × 6 | |
| lever states | 16 | gear lever, flap lever position (3 bits), WEP, canopy, trigger groups 1–2, … |
| edge counters | 8 | bomb release, rocket fire: 4-bit counters, incremented per press |
| `view_lag` | 8 | interpolation lag of what the player sees, 1/8-tick units (0–266 ms, §9) |

About 17 bytes raw. **Levers are sent as states, not toggles**, so a lost packet can never lose or double a gear selection. One-shot actions use **counters**: the server acts on the difference from the last counter it saw.

Each input packet (60 Hz) carries the **last 8 ticks** (67 ms) of commands: the first tick number (u32), then each tick delta-coded against the previous one (a 1-bit "same as previous" per field group). Typical size ≈ 60 bytes. Losing three consecutive packets loses no input.

The server keeps a per-client input queue keyed by tick and accepts ticks from its current tick up to 60 ticks (0.5 s) ahead; older and further-future ticks are dropped.

## 6. Snapshots

### 6.1 Rates
- **Server tick: 120 Hz** (the sim rate).
- **Snapshot rate: 30 Hz** (every 4th tick), 15 Hz in constrained mode (§3.4). Snapshots are stamped with their server tick (u32; wraps after 414 days).
- **Client input packets: 60 Hz**, each carrying two new ticks plus redundancy (§5.2).

30 Hz is the usual sweet spot for snapshot interpolation: lower rates force a longer interpolation delay (§8), higher rates cost bandwidth the Pi's uplink may not have.

### 6.2 Records
Two record types per aircraft:
- **Remote record**: what everyone else needs to draw, hear and aim at that aircraft.
- **Owner record**: sent only to the aircraft's owner, precise enough to re-simulate from (§7).

Moving ground objects and ships have their own smaller remote records. Static objects never appear in snapshots; their damage arrives as `ObjectiveState` and `Damage` events.

### 6.3 Quantisation

Remote record (NED world frame, `flight-dynamics.md` §1):

| Quantity | Encoding | Range | Max error |
|---|---|---|---|
| position N, E | 24-bit signed, 1/64 m | ±131 km | ±7.8 mm |
| altitude (−D) | 21-bit, 1/64 m, offset −1 000 m | −1 000 m to 31.7 km | ±7.8 mm |
| attitude | smallest-three quaternion: 2-bit index + 3 × 12 bits | full | ≈ 6 × 10⁻⁴ rad (0.034°), 3.6 mm at a 6 m wingtip |
| velocity | 3 × 15-bit signed, 1/32 m/s | ±512 m/s | ±0.016 m/s |
| angular velocity | 3 × 13-bit signed, 1/512 rad/s | ±8 rad/s | ±0.001 rad/s |
| aileron, elevator, rudder | 3 × 6 bits | ±δ_max | 1.6 % of travel |
| flaps, gear (per leg), canopy | 4 + 3 × 4 + 3 bits | 0–1 | visual only |
| engine N2 / afterburner stage | 10 bits | 0–100 % N2 + AB | ±0.2 % |
| throttle (for sound) | 6 bits | 0–1 | visual/audio only |
| state flags | 8 bits | trigger groups, engine running, smoke, fire, … | |

The smallest-three encoding drops the largest-magnitude quaternion component (the sign is fixed by negating the quaternion) and sends the other three, which lie in [−1/√2, 1/√2]. The angular bound is about 2·√3 times the per-component error of 1.7 × 10⁻⁴. The 8 mm position grid is below the size of a rivet at viewing distance and well inside the interpolation tolerance (§14.4).

Full remote record: ≈ 250 bits ≈ 31 bytes.

Owner record (to the owner only):

| Quantity | Encoding | Max error |
|---|---|---|
| position | 3 × 32-bit signed, 1/4 096 m (±524 km) | ±0.12 mm |
| velocity | 3 × 24-bit signed, 1/16 384 m/s | ±3 × 10⁻⁵ m/s |
| attitude | smallest-three, 3 × 20 bits | ≈ 2 × 10⁻⁶ rad |
| angular velocity | 3 × 20-bit signed, 1/65 536 rad/s | ±8 × 10⁻⁶ rad/s |
| rotor speed Ω, blade pitch | 2 × 16 bits | |
| actuator positions | 8 × 12 bits | |
| separation and lag states, fuel, temperatures | delta-coded against the baseline, usually unchanged | |
| last processed input tick, input slack (§10.3) | 32 bits | |
| **state hash** | 32 bits: hash of the server's full aircraft state at the snapshot tick | |

≈ 70 bytes. It replaces the remote record for the owner's own aircraft.

### 6.4 Delta compression
- **Per-entity baselines.** For each client and entity the server remembers the record last **acked** by that client (it maps acked packet sequences back to the records they carried) and up to 32 unacked records sent since. Each record is coded against that entity's acked baseline; its header names the baseline as a tick offset. The client keeps the last 32 received records per entity to resolve it. Per-entity rather than per-snapshot baselines are needed because the relevance system sends different entities at different rates. Memory on the server: 10 clients × 32 entities × 33 records × ~32 bytes ≈ 340 KiB.
- **No baseline** (new entity, or baseline older than 32 records): send the full record, which also carries the entity kind and aircraft id.
- **Field coding:** a change mask per field group; unchanged groups cost one bit.
- **Predictive position delta.** Position is coded as the residual from the baseline extrapolated by its own velocity over the tick gap, computed in **integer quantised units** so both ends get the identical prediction: `p_pred = p_base + round(v_base · Δticks / 120)` with the unit conversion folded into integers. Residuals use a 2-bit size class (zero, ±2⁵, ±2⁹, full width). A 6 g turn over a 150 ms baseline age leaves ≈ 0.7 m ≈ 42 units: one 10-bit residual per axis, instead of 24 bits absolute. Straight flight leaves zero.
- Velocity and angular velocity are coded as plain residuals against the baseline with the same size classes; attitude is always sent absolute (38 bits; delta-coding a smallest-three quaternion saves little).
- **Removal** is an explicit 1-bit-flagged record, never inferred from absence (an absent entity may just have been deferred).

Typical delta record: ≈ 8 bytes in steady flight, ≈ 21 bytes in hard manoeuvring. Budget figure in §11: 21 bytes.

### 6.5 Relevance and priority
Each (client, entity) pair has a priority accumulator. Each snapshot adds the entity's priority; entities are written in descending accumulator order until the packet budget (≤ 1 200 bytes, and the per-client rate budget) is reached; written entities reset to zero. Base priorities give these target rates:

| Distance from the client's aircraft or camera | Target rate |
|---|---|
| own aircraft | every snapshot (never deferred) |
| < 3 km | 30 Hz |
| 3–10 km | 10 Hz |
| 10–25 km | 3 Hz |
| > 25 km | 1 Hz (map and radar picture) |

Boosts: the client's selected target, anything that shot at or hit the client in the last 5 s, and anything inside a 15° cone around the client's gun line move up one band. The < 3 km band covers visual gun engagement range (≲ 1.5 km), so lag compensation (§9) deals with full-rate targets while medium-range missile tracks live in the 10 Hz band.

## 7. Own aircraft: prediction, reconciliation and determinism

### 7.1 Prediction
The client runs the **full `sortie-sim` model of its own aircraft** at 120 Hz, a few ticks *ahead* of the server (the lead, §10.3), so the stick moves the aircraft immediately. It keeps a 1 s ring buffer (120 entries) of (tick, quantised input, full aircraft state after the tick, including RNG stream positions).

Inputs are delivered to the server in time to be applied at the tick the client used them. Given the same starting state, the same input and the same session seed (turbulence and dispersion streams are seeded from the session seed and the net id, `atmosphere.md` §9), the server computes the same result.

### 7.2 Reconciliation
For each snapshot, the client takes the owner record for tick T and compares the **state hash** with the hash of its own predicted state at T, computed the same way.
- **Match** (the normal case): nothing to do.
- **Mismatch:** overwrite the stored state at T with the server's owner record (fields the record does not carry keep the client's values; they are driven by the same history and converge), then **re-simulate from T to the present** with the stored inputs. At 100 ms RTT that is ≈ 20–25 steps of one aircraft, well under 1 ms even on a Pi-class client **(est.)**.
- **Authoritative events** that change the aircraft (damage, collision, rearm) arrive tick-stamped on `Events`; the client applies them at their tick in its history and re-simulates in the same way.

Expected mismatch causes: damage and collisions (server-only knowledge), and the rare last-bit difference between platforms. In clean flight with no hits, M10 must show **< 1 % of snapshots** triggering a re-simulation **(est.)**.

### 7.3 Smoothing corrections
After a re-simulation, the difference between the old and new present pose becomes a visual offset that decays with τ = 0.1 s. Instruments and the HUD read the corrected sim state at once; only the drawn aircraft and cockpit camera are smoothed. Offsets over 20 m or 0.5 rad snap (they mean a teleport-scale event such as a respawn).

### 7.4 How much determinism the netcode needs
- **Required:** the same sim code (`SIM_VERSION`), the same quantised inputs, the same seeds and a deterministic step (PLAN §4.4, `flight-dynamics.md` §11). Without these, every snapshot would cause a correction.
- **Not required:** bit-exactness across platforms. The server's state is always the truth, and a mismatch is simply a correction. Routing sim transcendentals through `libm` (`flight-dynamics.md` §11) makes mismatches between an x86_64 client and an aarch64 server rare, which keeps re-simulations rare; it is an optimisation for this system, not a correctness requirement.
- **Implication for the sim:** an aircraft's step must depend only on its own state, its input, the environment and seeds. Any coupling between aircraft (collisions, a future wake-turbulence model) is server-only and reaches the client as a correction.

## 8. Remote aircraft: interpolation, extrapolation and smoothing

### 8.1 Interpolation
Remote entities are drawn at **render time = estimated server time − interpolation delay** (§10), between the two buffered records that bracket it.
- **Delay:** target = 2.5 snapshot intervals + 2 σ_jitter, clamped to 70–250 ms. At 30 Hz with σ = 8 ms that is ≈ 100 ms; in constrained mode (15 Hz) ≈ 180 ms. The 2.5 intervals let one snapshot be lost without starving the buffer.
- **Changing the delay** never jumps: render time runs up to 5 % fast or slow until it converges on the new target.
- **Position:** cubic Hermite using the positions *and* velocities of both records (velocity is in the record for exactly this reason). For a 6 g turn at 150 m/s the Hermite error over a 33 ms interval is under a micrometre, so quantisation dominates.
- **Attitude:** slerp between the two records. At 3 rad/s roll the interval angle is 0.1 rad and slerp is smooth enough; a Hermite form using both angular velocities is the upgrade if the visual tests show kinks at snapshot boundaries.
- **Control surfaces, gear, prop speed:** linear.

### 8.2 Extrapolation (buffer underrun)
Because the server simulates everyone, a remote player's bad connection never stops their aircraft on our screen. Underrun only happens when *our* downlink stalls, so all remote aircraft are affected together.
- **0–250 ms past the newest record:** second-order dead reckoning, p + vΔt + ½aΔt², with the acceleration a estimated from the last two records and clamped to 12 g; attitude integrated from ω.
- **250 ms–1 s:** acceleration fades to zero (linear continuation).
- **> 1 s:** hold the last pose and show a "link lost" indicator. No AI takes over.

### 8.3 Smoothing on recovery
When real data arrives after extrapolating, the pose error becomes a decaying visual offset (τ = 0.15 s); errors over 50 m snap. During extrapolation, local tracers and cosmetic hit sparks against that aircraft are suppressed, so the player does not see hits the server will not confirm.

## 9. Hit registration and lag compensation

**The server alone decides hits** (`ballistics.md` §9). Projectiles are deterministic functions of the fire event, the gun's RNG stream and the shooter's state, so they are not replicated individually.

### 9.1 What the shooter sees
The shooter's own aircraft is predicted (§7), so its guns fire from where the server also has it. Targets, however, are drawn ≈ RTT/2 + interpolation delay in the past. Without compensation the player would have to lead by their own latency, which differs per player and changes over time.

### 9.2 Rewind for projectiles
- Every input tick carries `view_lag` (§5.2): how far in the past, in ticks, the client was drawing remote aircraft at that moment.
- The server **validates** it: accepted within ±(2 σ_jitter + 2 ticks) of its own estimate (one-way latency + the client's reported interpolation delay), clamped to that window otherwise, and **capped at 250 ms**. A client cannot buy extra rewind by lying.
- Each projectile spawned from that tick stores its lag L. Throughout its flight, the swept collision test of `ballistics.md` §7.3 is run against targets' poses at ticks k − L and k + 1 − L instead of k and k + 1. The projectile flies through the shooter's view of the world for its whole life. Fractional L interpolates between history ticks.
- **Pose history:** the sim keeps each aircraft's pose (position, attitude) for the last **64 ticks** (533 ms) in a ring buffer: 64 × 56 bytes ≈ 3.6 KiB per aircraft, 115 KiB for 32 aircraft.
- Hit volumes are posed from the rewound pose; damage is applied at the **present** tick. A target that died or despawned before the rewound tick cannot be hit.
- AI shooters run on the server with zero lag and use L = 0.

### 9.3 Consequences and limits
- The usual trade-off: a victim who broke hard may still be hit up to 250 ms after the break from their point of view. The 250 ms cap bounds this; shooters beyond the cap get partial compensation and must lead for the rest.
- The shooter's client simulates its own projectiles against its interpolated targets for tracers and cosmetic sparks. Because the server uses the same time offset, what the shooter sees and what the server decides almost always agree. Confirmed hits and all damage come from `Hit` and `Damage` events.
- Remote shooters' tracers are spawned on other clients from `FireStart`/`FireStop` using the interpolated shooter pose: visual only.
- Lag compensation lives **in `sortie-sim`** (the history buffer and the per-projectile L), not in `sortie-net`. The L values arrive with the inputs, so a server session tape replays the exact same hits (§14.2).

## 10. Clock synchronisation

### 10.1 Round-trip time
The `Time` channel carries `Ping{client_time}` at 4 Hz and `Pong{client_time, server_tick, sub-tick fraction, server processing time}`. RTT samples (minus processing time) feed the standard smoothed estimators: SRTT with gain 1/8 and RTTVAR (mean deviation) with gain 1/4. σ_jitter is estimated from RTTVAR. Ack timing provides extra RTT samples for free.

### 10.2 Server clock estimate
The client estimates server time as the pong's server stamp + RTT/2, using the **lowest-RTT sample of the last 16** (queuing delay inflates RTT and is usually asymmetric; the fastest round trip is the least distorted). The estimate is corrected by **slewing** (running up to 1 % fast or slow), never stepping, unless the error exceeds 250 ms (initial sync or a route change).

### 10.3 Prediction lead
The client's sim must run ahead of the server so each input arrives just before the server needs it. Initial lead = RTT/2 + 1 tick + 2 σ_jitter (≈ 75 ms, 9 ticks, at 100 ms RTT and 8 ms jitter). After that, the server reports **input slack** in every owner record: how many ticks early the client's inputs for recent ticks arrived, and how many arrived late or never. A proportional-integral controller on the client adjusts its tick schedule by up to ±2 % of real time (117.6–122.4 ticks per wall-clock second; the sim Δt itself never changes) to hold slack at about 1 tick plus the jitter margin. Late inputs make it run ahead; excess slack makes it ease back. The sim never sees wall-clock time (PLAN §4.4): only the scheduler in `sortie-net` does.

### 10.4 Limits
Supported RTT up to 600 ms (the 1 s prediction history covers it). Above that for 10 s the client is disconnected with an explanatory reason.

## 11. Bandwidth budget

Assumptions: 28 B IPv4+UDP, 13 B header, 6 B snapshot header, 70 B owner record, 21 B per remote aircraft record (hard manoeuvring), 20 B of events per packet in combat, 30 Hz.

| Scenario | Remote records per snapshot | Snapshot size | Per client down | Server up (all clients) |
|---|---|---|---|---|
| Head-to-head, 2 players | 1 | 158 B | 38 kbit/s | 76 kbit/s |
| 10 humans, all within 3 km | 9 | 326 B | 78 kbit/s | 0.78 Mbit/s |
| 10 humans + 22 AI, typical spread (7 near, 12 mid, 12 far) | 7 + 12/3 + 12/15 ≈ 11.8 | 385 B | 92 kbit/s | 0.92 Mbit/s |
| 32 aircraft all within 3 km (worst furball) | 31 | 788 B | 189 kbit/s | 1.89 Mbit/s |

Upstream per client: ≈ 106 B × 60 Hz ≈ 51 kbit/s (8 ticks of input, acks, occasional pings). Server ingress for 10 clients ≈ 0.51 Mbit/s.

Conclusions:
- Every scenario fits one 1 200-byte snapshot, with room for up to ≈ 50 full-rate aircraft before deferral starts.
- A client needs ≈ 200 kbit/s down and 64 kbit/s up in the worst case: any broadband or mobile link.
- **Hosting the design point needs ≈ 2 Mbit/s upstream.** A home-hosted server with less sets fewer AI aircraft or a lower per-client budget; the relevance system then degrades distant aircraft first. The server console reports per-client and total bandwidth.
- A 1-hour session at the typical spread is ≈ 41 MB per client downstream.

Server CPU on the Pi (all **(est.)**, measured in M10): 32 aircraft at 120 Hz at 20–40 µs per aircraft step is 8–15 % of one core; projectiles tens of ms/s (`ballistics.md` §7.4); snapshot encoding ≈ 10 clients × 30 Hz × 50 µs ≈ 1.5 %. The server is single-threaded for determinism; ticks are never skipped. If a tick overruns, the server catches up, and sustained overrun logs a warning and refuses further AI spawns.

## 12. Security and anti-cheat posture

### 12.1 Trust boundaries
- **The client is never trusted for state.** It sends quantised inputs, view lag, spawn/chat requests and acks. Position, damage, ammunition, fuel, kills and objective state exist only on the server.
- **Speed hacks are impossible by construction:** the server consumes exactly one input per tick per client from a bounded queue (§5.2).
- **Input validation:** every field is range-checked after decoding (quantised widths already bound most), lever combinations are checked against the aircraft (no gear lever on fixed gear), and `view_lag` is clamped (§9.2).
- **Information exposure:** relevance limits what is sent beyond visual range; it is not a full anti-ESP system.
- **Not attempted:** client-side anti-cheat (meaningless for open-source software) and aim-bot detection. Mitigations are server authority, admin kick/ban, and server session tapes (§14.2), which can be replayed for review.

### 12.2 Robustness
- **Size checks first:** datagrams < 13 bytes or > 1 200 bytes are dropped. Unknown addresses get handshake processing only; a wrong `session_tag` drops the packet silently.
- **Bounded decoders:** every length or count field has a hard maximum checked before use. Nothing is allocated from an untrusted length beyond those limits. Decoders return `Result` and never panic (`clippy::unwrap_used` is denied workspace-wide, D-011).
- **Rate limits:** ≤ 4 connection requests/s per source address and 100/s server-wide; input packets ≤ 120/s per client (excess dropped); chat ≤ 1 message/s with a burst of 5; reliable queues capped (§3.3).
- **No amplification:** unauthenticated replies are never larger than the request that caused them (§4.1).
- **No encryption in v1.** Traffic is game state and public chat; the UI says chat is not private. The challenge token and password proof use a keyed hash (candidate: the `blake3` crate, which `sortie-tools bake` may also use for content hashes; justified in `docs/decisions.md` when added in M10). Authenticated encryption with connect tokens is the path if accounts are ever added.
- **Administration** happens through the server's local console or a local Unix socket only, never over the game protocol, so there is no remote-admin authentication to get wrong.

## 13. Mapping to crates

### 13.1 `sortie-net` modules

| Module | Contents |
|---|---|
| `wire::bits` | `BitWriter`/`BitReader`, bounded, no panics |
| `wire::quant` | quantisers for each field type, with their error bounds as tested constants |
| `wire::seq` | wrapping 16-bit sequence type and comparisons |
| `transport` | `Transport` trait; `udp` (std socket), `memory` (in-process pair), `conditioner` (§14.1) |
| `reliability` | packet header, ack tracking, RTT sampling |
| `channel` | reliable-ordered and unreliable channels, fragmentation and reassembly |
| `connection` | handshake and session state machine, tokens, timeouts |
| `protocol` | message enums, encode/decode, `PROTOCOL_VERSION`, `SIM_VERSION`, manifest hashing |
| `snapshot` | record types, per-entity baselines, delta coding, relevance accumulator |
| `clock` | SRTT/RTTVAR, server-time estimate, tick scheduler with lead control |
| `client` | prediction history and reconciliation, interpolation buffer, extrapolation, smoothing |
| `server` (feature `server`) | client table, input queues, snapshot building, rate control, admin console, session tape |
| `stats` | RTT, jitter, loss, bandwidth, corrections, extrapolation time; shown in the profiler overlay |

The dedicated server is a binary target `sortie-server` inside `sortie-net` (`required-features = ["server"]`). It links `sortie-sim`, `sortie-terrain` and `sortie-script` (missions run on the server) and **no** SDL, GL or audio, so it builds and runs on a headless Pi. PLAN §3 already lists the server as an optional part of `sortie-net`, so the layout does not change.

### 13.2 What `sortie-sim` must provide (designed in M3–M7, used in M10)
- `step(world, &TickInputs)` where inputs are keyed by net id per tick (`hecs` component `NetId`, PLAN §4.3).
- Cheap clone/restore of one aircraft's full state, including RNG stream positions, and a stable `state_hash()` over its quantised state.
- Per-aircraft RNG streams seeded from (session seed, net id).
- Kinematic proxy entities: remote aircraft whose pose is set from outside, used for cosmetic projectile collisions on the client.
- The 64-tick pose history and per-projectile lag offset for lag compensation (§9.2).
- No dependence of an aircraft's step on other aircraft (§7.4).

## 14. Testing

### 14.1 Link conditioner
All network code talks to a `Transport` trait. The conditioned transport wraps any other one, runs on a **simulated clock** and a **seeded RNG**, and applies: base latency, jitter (normal, clamped), loss (independent or bursty two-state Gilbert–Elliott), duplication, reordering, a bandwidth cap with a finite queue, and dropping of oversized datagrams. A whole server and N headless clients (driven by AI pilots or recorded inputs) run in one process, deterministically and faster than real time.

Profiles (one-way figures):

| Profile | Latency | Jitter σ | Loss | Reorder | Duplicate |
|---|---|---|---|---|---|
| LAN | 1 ms | 0 | 0 | 0 | 0 |
| Broadband | 20 ms | 3 ms | 0.1 % | 0 | 0 |
| Bad home Wi-Fi | 40 ms | 15 ms | 2 %, bursty | 1 % | 0.5 % |
| Mobile / long haul | 150 ms | 30 ms | 5 %, bursty | 2 % | 1 % |
| Hostile | 250 ms | 60 ms | 20 % | 5 % | 5 % |

The real-socket path is also tested on loopback under Linux `tc netem` with the same profiles, and on the Pi.

### 14.2 Replay
- **Server session tape:** `MissionLoad`, then per tick the inputs the server actually used (after starvation handling and clamping), joins, leaves and admin commands. Re-running it headless reproduces the session (bit-exact on the same platform). About 10 clients × 120 Hz × ~6 B ≈ 26 MB/hour before compression. This is also the raw material for gun-camera films and server replays (M9; `lac-study.md` §11).
- **Client packet trace:** every received datagram with its arrival time, replayable into a client for debugging interpolation and prediction offline.

### 14.3 Conformance and property tests
- **Golden vectors:** checked-in encoded bytes for every message and record type. A wire change without a `PROTOCOL_VERSION` bump fails them.
- **Handshake state machine:** expired tokens, replayed tokens, wrong salts, version and content mismatches, timeouts at every state.
- **`proptest`:** encode/decode round trips; every quantiser stays within its stated error bound over its whole range; sequence-wrap comparisons; reliable channels deliver exactly once and in order under arbitrary loss, duplication and reordering schedules.
- **`cargo-fuzz`:** packet decode, delta decode against a baseline, fragment reassembly, and arbitrary datagram sequences into the server; none may panic or exceed memory limits. cargo-fuzz needs a nightly toolchain, so the fuzz crate sits outside the workspace and runs in a scheduled CI job; the product stays on stable (D-003).

### 14.4 M10 acceptance metrics (proposed)
Under "Bad home Wi-Fi" with 2 and with 10 human clients plus AI, 10 simulated minutes each:
- zero disconnects; reliable messages delivered exactly once, in order;
- remote aircraft pose error against server truth at the same server time: p99 ≤ 0.1 m while interpolating; extrapolation on < 1 % of frames;
- own-aircraft re-simulations on < 1 % of snapshots in flight without hits or collisions;
- hit-registration fairness: a scripted shooter scores the same hits (≥ 95 % agreement by part) at 150 ms RTT as at 0 ms;
- bandwidth within §11; server tick time on the Pi recorded in `docs/perf-log.md`.

## 15. Decisions to log

1. Client/server, server-authoritative; dedicated server and in-process listen server share one code path; no lockstep, no P2P.
2. UDP via `std::net`, 1 200-byte payload cap, own 13-byte header with 16-bit sequences and a 32-bit ack field; reliable-ordered and unreliable channels; hand-written bit-packed little-endian codec.
3. Stateless challenge-token handshake with salts, padded requests, 5 s timeout; protocol version, sim version and content manifest hash must match; no content download in v1.
4. Server tick 120 Hz, snapshots 30 Hz (15 Hz constrained), client inputs 60 Hz carrying 8 ticks; levers as states, one-shot actions as counters.
5. Snapshots: per-entity delta against the acked baseline with integer predictive position deltas; stated quantisation widths (8 mm, 0.034°, 0.016 m/s); priority accumulator with distance bands; snapshots never fragment.
6. Own aircraft fully predicted; hash check per snapshot, rewind and re-simulate on mismatch; τ = 0.1 s visual smoothing. Bit-exactness helps but is not required.
7. Remote aircraft interpolated at ≈ 100 ms (70–250 ms adaptive) with Hermite position and slerp attitude; extrapolation 250 ms, fade to 1 s, then hold.
8. Hits resolved only on the server; projectiles carry a validated view-lag offset capped at 250 ms against a 64-tick pose history; lag compensation lives in `sortie-sim`.
9. Clock: 4 Hz ping/pong, smoothed RTT and jitter, min-RTT offset estimate, slewed corrections; prediction lead controlled by server-reported input slack with ±2 % time dilation.
10. Security: inputs only from clients, bounded non-panicking decoders, rate limits, no amplification, no encryption in v1, keyed-hash token and password proof, local-only administration.
11. Test harness: `Transport` trait with an in-memory and a seeded, simulated-clock link conditioner; server session tapes; golden vectors; `proptest`; `cargo-fuzz` outside the workspace on nightly.
12. `sortie-server` is a bin target of `sortie-net` behind the `server` feature, with no SDL or GL.

**Suggested PLAN.md touch:** none required. Optionally note the `sortie-server` binary under `sortie-net` in §3, and the M10 metrics of §14.4 under the M10 acceptance criteria.

## 16. Sources

1. Fiedler, G., *Networking for Game Programmers* (article series: UDP vs TCP, virtual connections over UDP, reliability and flow control), Gaffer On Games.
2. Fiedler, G., *Building a Game Network Protocol* (article series: serialisation strategies, packet fragmentation and reassembly, sending large blocks of data, reliable ordered messages, client–server connection), Gaffer On Games.
3. Fiedler, G., *Networked Physics* (article series: deterministic lockstep, snapshot interpolation, snapshot compression, state synchronisation), Gaffer On Games.
4. Fiedler, G., "Floating Point Determinism", Gaffer On Games.
5. Fiedler, G., *netcode.io* protocol standard (connect tokens, challenge, anti-amplification padding).
6. Valve Corporation, "Source Multiplayer Networking", Valve Developer Community.
7. Bernier, Y. W., "Latency Compensating Methods in Client/Server In-game Protocol Design and Optimization", Game Developers Conference, 2001.
8. Hook, B., "The Quake3 Networking Model" (description of the snapshot and delta-against-acknowledged-state design).
9. Frohnmayer, M., Gift, T., "The TRIBES Engine Networking Model", Game Developers Conference, 2000.
10. Aldridge, D., "I Shot You First: Networking the Gameplay of Halo: Reach", Game Developers Conference, 2011.
11. Ford, T., "Overwatch Gameplay Architecture and Netcode", Game Developers Conference, 2017.
12. Cone, J., "It IS Rocket Science! The Physics of Rocket League Detailed", Game Developers Conference, 2018.
13. Stallone, M., "8 Frames in 16ms: Rollback Networking in Mortal Kombat and Injustice 2", Game Developers Conference, 2018.
14. Gambetta, G., *Fast-Paced Multiplayer* (article series: client-side prediction and server reconciliation, entity interpolation, lag compensation).
15. Paxson, V., Allman, M., Chu, J., Sargent, M., RFC 6298, "Computing TCP's Retransmission Timer", IETF, 2011.
16. Elz, R., Bush, R., RFC 1982, "Serial Number Arithmetic", IETF, 1996.
17. Eggert, L., Fairhurst, G., Shepherd, G., RFC 8085, "UDP Usage Guidelines", IETF, 2017.
18. Deering, S., Hinden, R., RFC 8200, "Internet Protocol, Version 6 (IPv6) Specification", IETF, 2017 (minimum link MTU).
19. Gilbert, E. N., "Capacity of a Burst-Noise Channel", *Bell System Technical Journal* 39, 1960; Elliott, E. O., "Estimates of Error Rates for Codes on Burst-Noise Channels", *Bell System Technical Journal* 42, 1963.
20. Linux `tc-netem(8)` manual page (network emulation for the real-socket tests).
