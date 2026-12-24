# Reference study: Linux Air Combat (LAC)

*Written for Sortie milestone M0. These notes describe what LAC does and how, in our own words, so we can decide what Sortie needs. Nothing here is LAC code, LAC data or LAC prose. Where we mention LAC's numbers we label them as LAC's values, and they are for cross-checking only. They are never a source for Sortie (`docs/decisions.md` D-001).*

Version studied: **LAC 9.94f** (source tarball `Lac09p94f.tar.gz`, October 2026 beta) plus the author's online FAQ and changelog. Read on 2026-11-28.

---

## 1. Overview and lineage

- **Lineage.** LAC is a fork of **GL-117**, the early-2000s open-source jet combat game by Thomas A. Drexl and others. Robert J. Bosen ("AskMisterWizard") has developed it continuously since about 2015. He moved it from jets to WWII piston aircraft and added a client/server multiplayer layer. GL-117's skeleton is still visible everywhere: class names (`AIObj`, `DynamicObj`, `CSpaceObj`, `GLLandscape`), a procedurally generated heightfield world, cube-shaped collision volumes, missile/flare/chaff types left over from the jet era, and a single whimsical jet that is still in the roster.
- **Licence.** GPL-2.0-or-later, per the file headers.
- **Language and libraries.** C++ in a C-like style with heavy use of globals. Libraries are **SDL 1.2** and **SDL_mixer 1.2** (window, input, audio), **freeglut**, **GLU** and **legacy fixed-function OpenGL**. There are no shaders: geometry is drawn with immediate-mode `glBegin/glEnd` plus a few display lists and vertex arrays. Networking uses raw BSD sockets.
- **Size and structure.** About 27 translation units and roughly 110k lines of C++ in one flat directory. One file, `main.cpp`, holds about 27k lines covering the game loop, input, menus glue, views and config file text. The other big pieces are the AI/object/physics file (~8k), the GL-117-era mission collection (~7k), the cockpit/HUD renderer (~3k), the landscape renderer (~3.6k), the config loader/writer (~3.6k), the procedural terrain generator (~2k), the flight-model tuning file (~1.6k), the network API (~2.5k), and **one C++ source file per multiplayer mission**. Several of those mission files are byte-for-byte the same size (about 6k lines each), which suggests copy-and-edit cloning. Data is a `bin/` tree: about 85 `.3ds` models (only 3.6 MB in total, so very low poly), about 50 `.tga` textures (terrain, sky, effects and fonts, with no aircraft skins), about 125 `.wav` sound effects and voice clips, and 44 MB of uncompressed `.wav` music.
- **Build and run.** There is a Code::Blocks project and a tiny Makefile that compiles every `.cpp` with `g++ -Ofast` and links against GL/GLU/glut/SDL/SDL_mixer. An `install.sh` (run as root) copies data to a system location. The game runs as `lac`, and on first run it creates a hidden per-user `~/.LAC/` folder holding the config, controls, logfile and gun-camera history. Most players use the author's prebuilt AppImage, a Steam Deck AppImage, a Raspberry Pi 5 bundle or even a bootable PCLinuxOS ISO. Many players cannot compile it themselves, so distribution is a recurring pain point.

## 2. What players value

- **It runs anywhere.** It is smooth on old Intel iGPUs, the Pi 4/5 and the Steam Deck. This is LAC's biggest selling point, and the author advertises it constantly.
- **A broad WWII roster** (54 types) covering six nations plus bombers you can fly, each with distinct "character": turn fighters, energy fighters, dive bombers, heavy bombers with automatic defensive gunners.
- **Persistent online team battles** (Red vs Blue) against airfields, with strategic depth. Airfield damage persists, field repairs speed up when friendly fighters fly a CAP overhead, radar can be destroyed, bombers need escorts, and players "pop up" from canyons to stay under radar.
- **Always-populated servers.** "Replay blokes" are recorded human sorties that the server plays back. Together with local bots they keep a 10-slot mission busy even when one human is online.
- **Communication built for the cockpit.** It integrates deeply with Mumble voice: hotkeys change channel, push-to-talk works (even under Wayland), and team/mission/"secrecy" channels exist. There is also an in-game "Morse code radio" for typed text whose reliability falls off with distance, plus a "talking cockpit" that reads out target clock position and altitude.
- **Accessibility of control.** You can fly with mouse plus keyboard, a joystick, or a console game controller alone. A "tap menu" multiplexes many functions onto one button so a gamepad-only or Steam Deck player can reach comms and menus.
- **Bombing gameplay.** A map-mode Norden-style bombsight with a CCIP pipper, bomb arming delay, rockets, and dive bombing against ships.
- **A community gun camera** that the server records and that can later become replay missions.

### What is weak or dated (where Sortie should do better)

- **Visuals.** Fixed-function GL 1.x, per-vertex lighting baked on the CPU, distance fog as haze, cross-quad billboard trees, flat-shaded ocean, low-poly `.3ds` aircraft with no animated control surfaces in most models. The cockpit is **a generic 2D trapezoid panel with drawn gauges, the same for every aircraft**. There are two styles ("glass" digital or WWII round dials). There is no per-aircraft 3D cockpit.
- **Flight model.** Hand-tuned and arcade-derived (§4). Players tolerate it. The FAQ itself admits the models are approximate and were tuned by volunteers to feel right.
- **Frame-rate-coupled simulation.** The simulation advances by the measured wall-clock frame time scaled against a fixed nominal timestep. Many effects are tuned per frame or per call rather than per second. The physics was written around 60 fps and is now forced through a framerate cap of about 75 fps, explicitly to remove the advantage that faster machines had. That is a design smell we must not repeat.
- **Configuration UX.** Plain-text config files, plus one integer field (`NetworkMode`) used as a **bitfield of unrelated options**: peer-to-peer versus client/server, alternate keyboard map, segfault workaround, cockpit style, and so on. The built-in menus stopped responding to mouse clicks on some distros, so the author wrote a separate text-mode launcher to work around his own menus.
- **Stability.** The FAQ has an entry on avoiding segmentation faults during hard turns.
- **Netcode** is trusting and fragile (§8).
- **Content is code.** Aircraft parameters, missions, terrain placement and airfield layouts are hard-coded in C++, in long `if/else` chains keyed on aircraft type. Every new aircraft or mission means a recompile.
- **Gunnery simplifications.** Every aircraft fires from one common point with no convergence. Hits are tested against one axis-aligned box per aircraft, and "better gun placement" is faked as a lethality bonus. A random 20 % of hits are treated as "vital" hits.

## 3. Aircraft roster (types listed as facts)

LAC's internal type list has 55 aircraft IDs; the website advertises 54. Grouped by nation and role:

- **United States, fighters:** P-38 Lightning (F and L), P-39 Airacobra, P-40 Warhawk, P-47 Thunderbolt (B and D), P-51 Mustang (B and D), F4F Wildcat, F4U Corsair, F6F Hellcat.
- **United States, bombers and attack:** B-17, B-24, B-25, B-26, B-29, SBD Dauntless, SB2C Helldiver, TBF Avenger.
- **Britain:** Spitfire (Mk V and Mk IX), Hurricane, Typhoon, Tempest, Mosquito (bomber), Lancaster.
- **Germany:** Bf 109 (F and G), Fw 190, Bf 110, Me 163 Komet, Ju 87 Stuka, Ju 88, He 111, Do 17.
- **Japan:** A6M Zero (A6M2 and A6M5), Ki-43 Hayabusa, Ki-61 Hien, Ki-84 Hayate, N1K1, D3A "Val", B5N "Kate", G4M "Betty".
- **Soviet Union:** I-16, Yak-1, Yak-9, La-5, La-7, Il-2 Sturmovik.
- **Italy:** Fiat G.55, Macchi C.202.
- **France:** Dewoitine D.520.
- **Non-historic:** one "whimsical" jet trainer/fighter (the only type that carries guided missiles) and one generic placeholder.

Ground and naval objects include an airfield complex (one damageable "object"), a radar reflector, bunkers and depots, flak and artillery batteries, a "pocket battleship", an aircraft carrier, destroyers, trucks and tanks.

## 4. How LAC models flight

**Nature of the model: a tuned, state-variable arcade model, not a coefficient or 6-DOF model.** Each aircraft is a point mass whose attitude is three Euler angles stored in degrees: heading (`phi`), a climb angle (`gamma`, offset so that 180 means level) and roll (`theta`). Each step, control inputs adjust those angles directly through rate-like gains. Thrust and a set of multiplicative "drag" factors push the scalar speed toward an equilibrium, and the position integrates along the nose direction. There is no angle of attack, no lift coefficient, no moment of inertia tensor and no sideslip aerodynamics. Speeds are dimensionless fractions of an internal maximum. World units are roughly 7 m each (an inference from altitude comments: about 41 units per 1,000 ft), and time is milliseconds scaled to a nominal timestep.

**Per-aircraft parameters**, all set in C++ in one long chain keyed by aircraft ID, include:

- *Performance envelope:* maximum thrust, sustainable climb angle (the "max gamma" concept: climbing steeper than this bleeds speed), roll rate, a general "manoeuvrability" gain, maximum roll angle for the AI, an "inertia" factor relative to the P-38 that controls zoom-climb carry, and a dead-weight term for climb.
- *Speed thresholds,* as fractions: stall speed, flap limit speed, sea-level speed limit, compressibility onset (with a separate value when dive brakes are deployed), a turbulence onset dive speed, and a structural dive limit that tears the airframe apart.
- *Altitude behaviour:* an engine full-power altitude ratio (power falls off above it) and a service ceiling. A separate per-aircraft pair of "low-altitude drag" and "drag dissipation with altitude" constants was hand-tuned until the top speed at the critical altitude matched published figures.
- *Drag multipliers* for clean airframe, flaps (several levels, each with its own pitch-trim effect), gear, speed brake, ordnance load (each bomb or rocket cuts the sustainable climb angle), and climbing beyond max gamma.
- *Human factors:* blackout and redout sensitivity. *Systems:* fuel burn rate, torque multiplier (zero for counter-rotating twins), and a WEP (war emergency power) capable flag.
- *Combat:* durability (hit points), offensive and defensive (gunner) lethality, ammunition count, hardpoint racks, and an era tag (early war, late war, post war).

**Effects at a high level:**

- **Stall** is a speed threshold, lowered slightly by flaps. Below it, elevator and aileron authority scale down, and in a nose-high stall the nose is forced down a little at fixed intervals. There is no wing drop, spin or departure.
- **Compressibility** is another threshold. Above it the controls stiffen or lock and buffeting jitter is added; dive brakes (P-38 style) move the threshold.
- **Engine and altitude.** Top speed is allowed to rise with altitude up to a fixed fraction of max altitude and then decay. That is a crude stand-in for density and supercharger behaviour, implemented as a linear drag-versus-altitude ramp tuned per aircraft.
- **Torque** is optional by difficulty: a roll offset proportional to throttle, fading with speed.
- **Difficulty levels** gate realism features (torque roll, harsher compressibility, low-speed manoeuvrability penalties). There is also a global "action vs simulation" physics flag inherited from GL-117.
- **Gravity and energy** come from a sine-of-climb-angle term on the speed regulator, so climbing costs speed and diving gains it.

**Cross-check observations (LAC's values, not sources):** LAC's notes say its aircraft were tuned to within about 3–4 % of historical top speed at sea level and at the critical altitude. For example, its P-51D is tuned toward roughly a 3,200 ft/min climb and about 370 mph at sea level. The bombers were tuned toward published cruise and maximum speeds near 20,000–22,000 ft. The FAQ also says accuracy falls off at extreme speeds and altitudes. These figures can sanity-check our own published-data validation tests. They must never feed them.

**Gunnery and damage.** Bullets fly ballistic trajectories with gravity and drag, and tracers are drawn. A hit is any overlap between a projectile and the target's single axis-aligned cube, tested once per frame (a fast round can tunnel through). Damage subtracts from one durability pool. There are no subsystems except gameplay rules (for example, a bomb must fall about 5 s to arm). A random 20 % of hits deal bonus "vital" damage.

**AI.** Bots are a large numbered state machine of scripted manoeuvres (Immelmann, split-S style descents, shallow dives, defensive jinks and so on) driven by three per-pilot skill values (intelligence, aggressiveness, precision). Bombers run auto-gunnery. In multiplayer, bots claim hits on humans when the human sits inside a cone of fixed angular width ahead of them, rather than through ballistics.

## 5. Views, HUD and instruments

- **Cockpit view.** You see forward over a fixed generic instrument "chassis". The view mode is a single small enumeration: cockpit forward, back, left, right, up, down, chase, missile-follow, map, and a free menu/pause camera. Looking around **snaps between discrete directions** under the numpad or joystick hat; there is no smooth head-look or TrackIR. An extra "skew view up" lets the player shift the panel down, and FOV zoom can be stepped or cycled. The chassis bounces under high g. Blackout and redout darken or redden the screen, and the sun can dazzle when looked at. A HUD (with optional pitch-ladder bars) can be toggled on top of the panel.
- **External view.** A chase camera that orbits the aircraft at a fixed distance under the look keys, so any angle is reachable.
- **Autopilot.** A simple altitude-hold toggle.
- **Map mode.** A top-down map you can zoom and scroll. It doubles as the Norden bombsight screen when bombs are armed and the map is zoomed fully out. The bombsight shows a CCIP pipper and on-screen calibration hints.
- **No true padlock.** Instead LAC has a strong **target-selection** concept: cycle targets, nearest enemy, nearest ground target, previous/next. A HUD frame marks the target, with IFF colouring (bright for humans, pale for bots, purple for shared objects). The talking cockpit announces clock position and altitude ("angels").
- **Instruments.** An altimeter, airspeed, climb rate, turn and bank, heading tape, throttle/thrust bar (which also shows WEP), weapon/ordnance counters, and a **radar scope** with several zoom ranges. The radar is disabled when your HQ radar is destroyed and turns yellow as a warning when high-altitude bombers approach. Network-era additions include a 3-line scrolling system message panel with a repeat counter, a Mumble channel panel, a Morse radio strip, and a "mission router" panel of blinking LEDs showing which players' packets are arriving.

## 6. Missions

- **Offline:** three implemented tutorials (flight basics, air-to-ground with guns and rockets, dogfighting against bots) and an empty-ocean free-flight mission. The docs count these as "four offline missions". A fourth tutorial and about 25 GL-117 single-player mission classes (dogfights, convoys, ship and tank strikes, canyon runs) are still *declared* in the header but no longer implemented, so the offline campaign is essentially gone. Any 10-player network mission also works offline as bots-only practice when no server answers.
- **Head-to-head:** two players, peer-to-peer or through the server, with airfields and flak.
- **Network battles 01–10:** the core of LAC. These are persistent 10-slot Red-vs-Blue missions on several terrains (island/sea, desert with canyons, alpine). Each side owns a line of airfields, with HQ fields in the middle and outlying fields north and south. Victory comes from destroying all of the other side's strategic airfields and ships. Airfields have strong flak up to about 10,000 ft and repair over time, faster under a friendly CAP. Some HQs are protected by a battleship that keeps the field's strength above a floor until it is sunk. Damage persists only while at least one player stays connected. On victory there is music and a 15-second countdown, and then everyone still airborne is removed.
- **Server ("replay") missions:** the server replays recorded gun-camera sorties as "blokes", for example bomber formations striking an HQ.
- **Structure.** Each mission is a C++ class with three virtual hooks: *start* (build the terrain, flatten runways, place objects, assign aircraft), *process timer* (each-tick objective logic, win/lose checks, scripted events) and *draw* (mission overlays). Missions are compiled in, there is no scripting, and there are 32 "realms" (parallel server instances) each holding the same mission set.
- **Pilot career.** A small roster of named AI wingmen and per-pilot score, kill and ranking records, inherited from GL-117 and lightly used.

## 7. Controls and configuration

- **Devices.** Keyboard (a full-size layout with the numpad for views is assumed), mouse as the flight stick, joystick or HOTAS axes, and USB console gamepads. Steam Deck has a dedicated mapping. Laptop and Pi 400 keyboards get an optional "double-mapped" layout that moves the zoom functions.
- **Default concept.** Stick on mouse or joystick. Rudder and throttle on joystick axes or keys. Look and zoom on the numpad. Weapons on the primary and secondary fire buttons, with a weapon-select key. Flaps, gear, speed brake, WEP and trim on keys. Map, radar zoom, target cycling and IFF on keys. Caps Lock toggles the main keys into Morse typing mode. About ten function keys handle Mumble channel switching and mute/deafen.
- **Mouse flight** options are absolute or relative mode, sensitivity, axis reversal, and an "auto-rudder" amount that mixes rudder into aileron input for players with no rudder control. Mouse buttons map to fire, secondary weapon and weapon select.
- **Joystick handling.** SDL 1.2 opens every joystick present. Each function is bound to an axis or button **by numeric index only**, with no device identity, so plugging devices in a different order breaks the setup. There are no curves or deadzone profiles beyond what the code hard-wires. There is a "throttle triple modifier" key for coarse throttle steps.
- **Comms macros.** About 20 bindable canned Morse/Mumble messages.
- **Configuration.** Two self-documenting text files in `~/.LAC/`. `LacConfig.txt` holds general settings. `LacControls.txt` holds about 70 key bindings and about 50 joystick bindings, each a named function set to a key code or a button/axis index. On top of these sit an in-game Setup Options menu with a control-rebinding screen, command-line overrides, and the external text-menu launcher. The general config covers video (resolution, quality 0–5, view range, effects toggles), audio, difficulty, a default aircraft/mission/spawn point for unattended start, network identity and addressing (the server as four octet fields or a DNS name, ports, player slot, realm, handle, a shared password, the transmit interval), and the overloaded `NetworkMode` bitfield. Defaults are conservative: a 1280×720 window at quality 3.
- **Data layout.** The installer puts read-only data in `/usr/share/lac/`, with `models/`, `textures/`, `sounds/` and `music/` subfolders, found relative to the binary. Per-user state lives in `~/.LAC/`: the two config files, a verbose `logfile.txt`, the gun-camera history, and pilot save data. Terrain is regenerated procedurally in code at mission start, and the result is dumped to a "last terrain" file. A 512×512 16-bit heightmap file, if present, overrides the generator. Because terrain is a product of code, **two players on different LAC versions can see different terrain** in the same mission, which the changelog acknowledges for head-to-head.

## 8. Multiplayer design

- **Transport.** UDP only, on one fixed port. No TCP. Voice is outsourced to a separate Mumble server.
- **Topology.** Two modes. *Peer-to-peer* exists only for the 2-player head-to-head mission: each side enters the other's IP and must forward the port. *Client/server* covers everything else. The central LAC server is essentially a **relay/reflector**: clients send to it and it re-sends each packet to the other players in the same realm and mission. It also stores traffic for the gun camera and injects replay blokes. The server software does not ship in the client tarball.
- **Authority model: fully client-authoritative.** Each client simulates its own aircraft and broadcasts its state. **The shooter detects hits locally and "claims" the damage**: the claim (target slot plus amount) rides in its next state packet, and the victim's client applies it to itself. A kill is a claim large enough to exceed the victim's remaining durability. Damage to airfields and ships is claimed the same way, and every client keeps its own copy of the strategic state, which converges by gossip. It can take up to about 20 s for a newcomer to learn airfield status. Bots are simulated **locally on each client and not synchronised**, so each player sees different bots, and the docs tell players to ignore them when humans are present.
- **What is sent.** One fixed-size binary record per tick, written straight from memory with host-endian floats. In broad terms it carries routing (version, mission, realm, player slot), the full kinematic state (position, attitude angles, speed), the pilot's current control inputs, packed status flags (configuration, firing, gun camera), one piggy-backed damage claim, a multiplexed byte that also carries Morse characters, and a short check value. A few administrative message types handle version and handle exchange and server-pushed text.
- **Tick rate.** Each client transmits every 100 ms in odd-numbered realms and every 200 ms in even ones (5–10 Hz). Latency is described as about 200–300 ms end to end through the single New York server.
- **Remote motion.** On each packet the remote aircraft **snaps** to the reported pose. Between packets it is dead-reckoned by running the local flight model with the last received control inputs. There is no interpolation buffer, no sequence numbers and no reordering protection, so out-of-order packets make planes jump backward and forward, and close formation flight causes collisions. After about 3 s of silence a remote player is handed to bot AI, which visibly flies it away, until packets resume.
- **Lobby and matching.** There is no lobby. The player picks a realm and mission. Slots 1–10 are self-assigned: odd slots are Red and even slots Blue. Collisions are resolved by a newcomer-yields negotiation that steps to the next slot on the same team. A server text-message command and a separate "network manager" tool show who is online.
- **Security and cheating.** The check value is an XOR-based hash keyed by a shared plaintext password from the config file. It is an integrity tag at best and gives no authentication. A modified client can teleport, claim unlimited damage against anyone, or "destroy" airfields. Nothing is server-validated, and the community relies on trust and moderation.

## 9. Gun camera, replay and recording

When the player presses the gun-camera key, the client sets a flag in its outgoing packets and **the server records the mission's traffic**. A local history file notes realm, mission and start time. Admins can turn recordings into "server missions" that replay the recorded aircraft as blokes, which human players can then fight alongside or against. Some public replays were re-recorded through as many as ten generations, accumulating jitter each time. There is no local replay viewer, no free camera and no video export.

## 10. Graphics approach and low-end performance

- **World.** A 512×512 procedurally generated heightfield (fractal plus Gaussian smoothing and erosion passes), per-cell surface types (grass, several forest types, rock, sand, glacier, water depths, runway, town), wrapped or tiled. Missions flatten rectangles for runways. Terrain is drawn as textured quads and triangles in distance bands with coarser detail far away, chosen by a global quality level from 0 to 5 and a view-distance setting. Lighting is precomputed per vertex on the CPU and modulated by "dynamic light" from explosions and muzzle flashes, also on the CPU. Haze is GL fixed-function fog. The sky is a dome with sun, high cloud layer and stars at night.
- **Vegetation** is billboard trees (one rotated quad at low quality, two crossed quads at high quality) sprinkled per forest cell near the camera.
- **Objects** are `.3ds` meshes, mostly with material colours rather than textured skins. The loader reads meshes, materials and UVs and skips the keyframe/hierarchy data, so models are **rigid single objects**: no moving control surfaces, gear animation or spinning propellers. Only a few "HD" community models exist. The GL context asks for a 16-bit depth buffer (with a 5-5-5 colour fallback), which shows how old the baseline target is.
- **Effects** are sprite smoke trails, explosions, black smoke and flashes. A bitmap font draws text.
- **Performance character.** It is fast mainly because it draws very little: low-poly meshes, short view ranges, no shader cost, no shadows, no post-processing. The author reports good frame rates on a Pi 5 at 720p and acceptable rates on Celeron/Intel iGPU machines at reduced quality. Weak spots are the CPU cost of immediate mode with very many tiny draw calls (it scales badly with view range, and some drivers such as Nouveau suffer badly) and menu mouse polling that was very slow on some Intel/AMD drivers.

## 11. Implications for Sortie

**Must have (players will expect these):**

1. Runs smoothly on a Pi 5, Steam Deck and old Intel iGPUs. This is the bar LAC sets. We must match it while looking far better, which is exactly our Potato tier.
2. Broad WWII roster across at least six nations, including flyable bombers with automatic defensive gunners, plus a credible ordnance set (bombs with arming delay, rockets, a level-bombing sight, dive bombing).
3. Red-vs-Blue strategic airfield war: persistent damage, repair rates, flak envelopes, radar sites that can be destroyed, ships, and a clear victory flow. This is LAC's best design idea, and the concept is generic.
4. Missions that always feel populated: AI that fills empty slots. Replays as content is a feature worth reinventing properly.
5. Mouse, keyboard, joystick and gamepad-only play. A one-button radial or "tap" menu for keyboardless devices. Laptop-friendly default bindings.
6. Target selection with spoken or written clock-and-angels callouts, a radar scope that can be denied, IFF colouring, and a scrolling message log.
7. Built-in text chat and good voice integration. At minimum, push-to-talk and channel switching. Native voice is a later decision.
8. A 2-player direct-connect mode that needs no server.

**Avoid:**

- Frame-rate-coupled physics and a forced fps cap. Sortie's fixed-step 120 Hz sim (PLAN §7.1) makes frame rate irrelevant to fairness.
- Content in code. Aircraft, missions and layouts belong in data (`aircraft.ron`, Lua missions), with validation tests.
- Overloaded config bitfields and a menu system that can break. One settings model, editable in-game and as TOML, with migration.
- A raw struct on the wire, host-endian floats, no sequence numbers, snap-to-packet rendering, shared-password "auth", and client-claimed damage.
- One AABB per aircraft and per-frame point tests for bullets.
- One generic cockpit for all aircraft.

**Opportunities to exceed LAC:**

- **Flight model.** A real 6-DOF coefficient model with AoA-based stall, spins, a proper ISA atmosphere and supercharger curves, compressibility drag rise and Mach tuck, P-factor and torque, gear contact physics, and automated envelope tests against published data. LAC's own FAQ concedes its weakest point here.
- **Netcode.** Server-authoritative hit validation (or at least server-checked claims with lag compensation), sequenced and versioned little-endian packets, snapshot interpolation with a jitter buffer plus extrapolation, bots simulated on the server and synchronised to everyone, and a real lobby and server browser. Tick rates of 20–30 Hz are affordable with delta compression.
- **Replay.** A local deterministic recorder with free camera and export, built on our deterministic sim (PLAN §4.4). Server-side "ghost" playback becomes a feature rather than an admin task.
- **Gunnery and damage.** Per-gun positions and convergence, swept ray tests against per-part hit volumes, and subsystem damage that feeds the aerodynamics.
- **Visuals.** Per-aircraft 3D cockpits with working gauges, animated surfaces, gear and props, damage states, atmospheric scattering haze, and modern cheap techniques (impostors, clipmaps, single-pass shading) at a draw-call budget well below LAC's thousands of immediate-mode batches.
- **Distribution.** Flatpak and AppImage for x86_64 and aarch64 from CI. No root installer, and no expectation that players compile.

---

## Sources consulted

Local copy of the LAC 9.94f source tarball (read only, never built or run), extracted under the M0 scratch directory `lac-src/x/Lac09p94f/`:

- `README.txt`, `WhatsNew.txt`, `Makefile`, `Lac09p94F.cbp`, `install.sh` (skimmed)
- `FlightModel.cpp`, `aiobject.h`, `aiobject.cpp` (parameter initialisation, `move`, `collide`, AI state machine)
- `NetworkApi.h`, `NetworkApi.cpp` (packet layout, authentication, inbound handling, outbound damage claims)
- `mission.h`, `MissionNetworkBattle01.cpp` (structure of start, processtimer and draw), other `MissionNetworkBattle*.cpp` (sizes and duplication)
- `cockpit.cpp` (instrument functions, chassis), `glland.h`, `glland.cpp`, `land.h` (terrain), `effects.h`, `audio.h`, `pilots.h`
- `main.cpp` (view modes, input event handlers, joystick setup, video mode, frame limiter), `conf.cpp` (config and control keys), `mission.cpp` (tutorial, free-flight and head-to-head definitions, inbound telemetry handling), `3ds.h`/`3ds.cpp` (supported chunks), `dirs.cpp`, `install.sh`
- Listing of `bin/models`, `bin/textures`, `bin/sounds`, `bin/music`

Web:

- https://sourceforge.net/projects/linuxaircombat/files/ (and its RSS listing)
- http://askmisterwizard.com/2019/LinuxAirCombat/LacOnlineDocs.htm
- http://askmisterwizard.com/2019/LinuxAirCombat/LacFaq.htm
- http://askmisterwizard.com/2019/LinuxAirCombat/LinuxAirCombatChangeLog.htm
- http://askmisterwizard.com/2019/LinuxAirCombat/LAC%20Software%20Technology.htm
- http://askmisterwizard.com/2019/LinuxAirCombat/Lac%20Advanced%20Flight%20Training.htm
