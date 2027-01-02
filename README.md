<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo_dark.svg">
  <img src="docs/media/logo_light.svg" width="300" alt="Sortie" />
</picture>

**A free, open-source modern jet combat simulator for Linux and Windows, built to run well on modest hardware.**

[![Rust: 2024 edition](https://img.shields.io/badge/Rust-2024%20edition-a3265e?style=flat-square)](Cargo.toml)
[![Graphics: OpenGL 3.3 or GLES 3.0](https://img.shields.io/badge/graphics-GL%203.3%20%7C%20GLES%203.0-4a5650?style=flat-square)](#quality-levels)
[![Flight model: 120 Hz](https://img.shields.io/badge/flight%20model-120%20Hz-4a5650?style=flat-square)](#proof)
[![License: MIT or Apache-2.0](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-4a5650?style=flat-square)](#license)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero_dark.jpg">
  <img src="docs/media/hero_light.jpg" width="820" alt="Two F-16Cs in flight over the Owens Valley in low sun" />
</picture>

<sub>F-16Cs over the Owens Valley, captured in-game. Every screenshot below is taken on High unless noted otherwise.</sub>

[Website](https://atharvajshinde.github.io/Sortie/) · [Install](#install) · [First flight](#first-flight) · [Online](#play-online) · [Controls](#controls) · [Proof](#proof) · [Development](#development)

</div>

Fly seven modern tactical jets (**F-16C**, **F-15C**, **F/A-18C**, **F-22A**, **F-35A**, **Tejas Mk 1**, and the fictional **[XF-15 Altair](#the-xf-15-altair)**) across three 164 × 164 km theaters built from real elevation data and satellite imagery: California's **Sierra Nevada**, Norway's **Nordland** coast around Bodø, and the Kashmir valley below the high **Himalayas**. Each aircraft has its own 6-DOF flight model, fly-by-wire control laws, interactive 3D cockpit, and weapons suite.

Sortie is written from scratch in Rust on OpenGL 3.3 / OpenGL ES 3.0. It is designed to hold 60 fps on integrated Intel graphics, Steam Deck, and Raspberry Pi 5 (see [Frame cost](#frame-cost) for what has and has not been benchmarked so far).

## Overview

- **Seven playable jets:** F-16C, F-15C, F/A-18C, F-22A, F-35A, Tejas Mk 1, and the unarmed fictional XF-15 Altair. Afterburners, animated exhaust nozzles, angle-of-attack and G limiters, and moving gear, flaps, and airbrakes. Twin-engine aircraft simulate, damage, and shut down each engine independently. The F-22A and F-35A carry their weapons internally behind bay doors that open to fire.
- **Interactive 3D cockpits:** Every switch, knob, and MFD bezel button works. Behind the panel sit simulated electrics, fuel, hydraulics, environmental/oxygen, engines, flight computer, navigation, radios, radar, countermeasures, and stores. Battle damage and mishandling trigger localized failures, warning lights, audio cautions, and in-cockpit checklists. Much of the internal systems behavior is [estimated from public sources](#what-is-estimated).
- **Air-to-air and air-to-ground combat:** Cannon, heat-seeking missiles (AIM-9, and R-73 on the Tejas) and radar-guided ones (AIM-120, and Derby on the Tejas), Mk 82 bombs, flares, chaff, ECM jammers, and stealth detection modeling (radars spot the F-22A and F-35A much later head-on, earlier from the beam, and immediately when their weapon bays open).
- **45 missions, a campaign, and free flight:** 29 training flights, 15 combat missions across Sierra Nevada and Nordland, *Racing the Moon* for the XF-15 Altair, a 10-mission campaign with five airframes to lose, and free flight.
- **[Structured training](#training) and logbook:** Per-jet progression from Assisted (the game handles untouched switches) to Full (every switch is yours), with scored lessons, a check flight, and a logbook tracking hours, landings, losses, and qualification across all seven jets.
- **Three real-world maps and optional [HD Terrain Packs](#terrain-packs):** Sierra Nevada, Nordland (open sea, fjords, and the Lofoten islands) and the Himalayas (Srinagar airport at 1,655 m, lakes, and Nun at 7,135 m), with close-up rock, grass, and streams. In the Himalayas the houses, roads, and the civil side of the airport stand where the real ones do; the map is for free flight and online play and has no missions or pack yet. Optional packs for the other two add 2.5–5 m elevation, thousands of real buildings, and high-resolution orthoimagery (Sierra) on Medium and High.
- **Ships and naval air defense:** Cargo vessels, fishing boats, and an armed warship patrol Nordland with wakes, night lamps, solid collisions, and synchronized online state. The warship engages with an 11 km radar missile and twin close-in guns inside 1.5 km; staying low over the water, dropping chaff, and beaming its radar are the way in.
- **Cold start, taxi, and an active airbase:** Manual or one-key startup from battery to generator, ground crew pulling chocks, real marshalling hand signals out to the runway and back onto the stand, apron personnel, and solid buildings and vehicles.
- **Damage, crashes, and ejection:** Collapsing gear, survivable belly landings, break-away wings/tails/noses, and persistent burning wrecks. The ejection seat follows real-world envelope limits: canopy jettison, rocket rails, drogue chute, main canopy, and landing roll or life raft on water, for both you and AI pilots.
- **Online multiplayer:** Free-for-all, teams, or duels over LAN or direct IP, with optional AI pilots, full cockpit systems support, and a standalone headless server (`sortie-server`).
- **Hangar:** Up to five weapon loadouts per fighter, five liveries per jet (four for the XF-15), and animated control surfaces.
- **Weather, night, and atmosphere:** Five weather presets up to thunderstorms with rain and lightning, clouds that obscure aircraft, an accurate starfield and moonlight, dynamic apron/landing/afterburner lights, Mach vapor cones, sonic booms, wingtip vapor, contrails, and low-pass dust or sea spray (configurable between vivid and realistic).
- **Spoken radio and spatial audio:** Synthesized wingman, controller, and instructor calls with subtitles and volume controls, plus speed-of-sound delayed launches and gunfire from other aircraft and ships.
- **Performance and input:** Built-in AMD FSR 1 upscaling (automatic on Low when frames run late), runway rumble and camera shake, and fully rebindable keyboard, mouse, gamepad, and joystick controls.

**Known limitations:** There are no moving road vehicles, no laser-guided bombs, and no public internet server browser yet. Typing radio frequencies directly in the F-35A is not yet interactive, aircraft do not cast shadows under night apron lamps, the fuselage center section does not split in half on impact, checklists are not read aloud, and the ejection parachute cannot be steered.

## Screenshots

<table>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cockpit_dark.jpg">
  <img src="docs/media/cockpit_light.jpg" width="400" alt="View from the F-16C cockpit, with the HUD, radar and stores displays" />
</picture>
<br><sub>F-16C cockpit. Displays read live data from the simulation.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/afterburner_dark.jpg">
  <img src="docs/media/afterburner_light.jpg" width="400" alt="An F-16C from behind with its afterburner lit" />
</picture>
<br><sub>Afterburner, lighting above 75% throttle.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/airbase_dark.jpg">
  <img src="docs/media/airbase_light.jpg" width="400" alt="Hangars, control tower and radar dome beside the runway" />
</picture>
<br><sub>Sierra Range airbase, with a 3 km runway.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hangar_dark.jpg">
  <img src="docs/media/hangar_light.jpg" width="400" alt="The hangar loadout page, with the F-16C carrying missiles and drop tanks" />
</picture>
<br><sub>The hangar loadout screen.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/nordland_dark.jpg">
  <img src="docs/media/nordland_light.jpg" width="400" alt="The air base on the Nordland coast beside the open sea, with hills behind it" />
</picture>
<br><sub>Nordland Air Base on the coast at Bodø.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/lofoten_dark.jpg">
  <img src="docs/media/lofoten_light.jpg" width="400" alt="Steep green peaks of the Lofoten islands rising from the sea" />
</picture>
<br><sub>The tip of the Lofoten islands across the Vestfjord.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/kashmir_dark.jpg">
  <img src="docs/media/kashmir_light.jpg" width="400" alt="Fields and woods of the Kashmir valley, with a wall of snowy mountains behind" />
</picture>
<br><sub>The Kashmir valley, with the Himalayas behind it.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/nun_dark.jpg">
  <img src="docs/media/nun_light.jpg" width="400" alt="Two steep snow peaks above a glacier" />
</picture>
<br><sub>Nun (7,135 m) and Kun, the highest peaks on the map.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f15c_dark.jpg">
  <img src="docs/media/f15c_light.jpg" width="400" alt="An F-15C with both afterburners lit, over the hills at sunset" />
</picture>
<br><sub>F-15C with both afterburners lit.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/fa18c_dark.jpg">
  <img src="docs/media/fa18c_light.jpg" width="400" alt="An F/A-18C climbing in a turn" />
</picture>
<br><sub>F/A-18C climbing in a turn.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f15c_cockpit_dark.jpg">
  <img src="docs/media/f15c_cockpit_light.jpg" width="400" alt="View from the F-15C cockpit, with three mirrors and two columns of engine gauges" />
</picture>
<br><sub>F-15C cockpit, with twin engine gauge columns.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/fa18c_cockpit_dark.jpg">
  <img src="docs/media/fa18c_cockpit_light.jpg" width="400" alt="View from the F/A-18C cockpit, with two displays, a keypad and a compass between them" />
</picture>
<br><sub>F/A-18C cockpit, shifting more information onto MFDs.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f22a_dark.jpg">
  <img src="docs/media/f22a_light.jpg" width="400" alt="Two F-22As at dawn" />
</picture>
<br><sub>F-22As at dawn.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f35a_dark.jpg">
  <img src="docs/media/f35a_light.jpg" width="400" alt="An F-35A low over a Norwegian fjord" />
</picture>
<br><sub>F-35A over a fjord in Nordland.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f22a_cockpit_dark.jpg">
  <img src="docs/media/f22a_cockpit_light.jpg" width="400" alt="View from the F-22A cockpit, with a HUD and three large displays" />
</picture>
<br><sub>F-22A cockpit.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f35a_cockpit_dark.jpg">
  <img src="docs/media/f35a_cockpit_light.jpg" width="400" alt="View from the F-35A cockpit, with one wide display and no HUD glass" />
</picture>
<br><sub>F-35A cockpit, with a single panoramic display and helmet-mounted HUD symbology.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/tejas_dark.jpg">
  <img src="docs/media/tejas_light.jpg" width="400" alt="A Tejas Mk 1 over the Sierra Nevada" />
</picture>
<br><sub>Tejas Mk 1, a tailless delta with one engine.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/tejas_cockpit_dark.jpg">
  <img src="docs/media/tejas_cockpit_light.jpg" width="400" alt="View from the Tejas cockpit, with a pale grey panel and three displays" />
</picture>
<br><sub>Tejas cockpit, with three displays and two small standby screens.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/switches_dark.jpg">
  <img src="docs/media/switches_light.jpg" width="400" alt="Looking down at the consoles of the F-15C, with an orange ring round the battery switch" />
</picture>
<br><sub>Cold F-15C: an orange ring highlights the next checklist switch.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/stand_dark.jpg">
  <img src="docs/media/stand_light.jpg" width="400" alt="View from the F-15C on the apron during engine start, with the crew chief on the left, a marshaller ahead and a blue line that leads to the runway" />
</picture>
<br><sub>Engine start on the apron: the crew chief waits, and a marshaller will guide you out.</sub>
</td>
</tr>
<tr>
<td width="50%">
<img src="website/media/livery_display.webp" width="400" alt="F-16C in orange, white and green" />
<br><sub>F-16C in display team colors.</sub>
</td>
<td width="50%">
<img src="website/media/livery_aggressor.webp" width="400" alt="F/A-18C in brown and sand camouflage" />
<br><sub>F/A-18C aggressor livery.</sub>
</td>
</tr>
<tr>
<td width="50%">
<img src="website/media/livery_leader.webp" width="400" alt="Grey F-15C with green and yellow tail fins" />
<br><sub>F-15C squadron leader livery.</sub>
</td>
<td width="50%">
<img src="website/media/livery_black.webp" width="400" alt="F-16C in black" />
<br><sub>F-16C night black livery.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/belly_dark.jpg">
  <img src="docs/media/belly_light.jpg" width="400" alt="An F-16C slides along the runway on its belly" />
</picture>
<br><sub>Gear-up belly landing.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/wreck_dark.jpg">
  <img src="docs/media/wreck_light.jpg" width="400" alt="The wreck of an F-16C burns beside the airbase" />
</picture>
<br><sub>Wrecks remain where they come to rest.</sub>
</td>
</tr>
</table>

## The XF-15 Altair

**The XF-15 Altair is fictional.** Inspired by NASA's real F-15 ACTIVE research aircraft, it is an unarmed experimental F-15 fitted with twin F-22-class engines, forward canards, and round thrust-vectoring nozzles that deflect up to 20 degrees in every axis.

<table>
<tr>
<td width="50%">
<img src="website/media/xf15_standard.webp" width="400" alt="XF-15 in midnight blue with a constellation in white lines and one gold star" />
<br><sub>First Magnitude: the constellation Aquila in true positions, with Altair in gold.</sub>
</td>
<td width="50%">
<img src="website/media/xf15_metal.webp" width="400" alt="XF-15 in bare metal with heat stains round the engines" />
<br><sub>Bare metal.</sub>
</td>
</tr>
<tr>
<td width="50%">
<img src="website/media/xf15_test.webp" width="400" alt="XF-15 in white with orange wing tips and fins" />
<br><sub>Flight test markings.</sub>
</td>
<td width="50%">
<img src="website/media/xf15_black.webp" width="400" alt="XF-15 in matte black" />
<br><sub>Matte black.</sub>
</td>
</tr>
</table>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/xf15_cockpit_dark.jpg">
  <img src="docs/media/xf15_cockpit_light.jpg" width="820" alt="View from the XF-15 cockpit, with a page for canards and nozzles where others have radar" />
</picture>

With no weapon controls, its cockpit replaces the radar display with a live canard and thrust-vectoring telemetry page and adds a builder's plate on the left side.

Select it in the Hangar or launch directly with `cargo run --release -p sortie-app -- --aircraft xf15`. Because it carries no weapons, it is limited to free flight, its own training track, and one dedicated mission: **Racing the Moon**.

In **Racing the Moon**, a fictional solar eclipse sweeps across the Sierra at Mach 2.05 (with a shadow roughly 20 times narrower than a real eclipse). You launch ahead of the umbra, let it catch you, hold inside totality for 74 seconds on dimmed instruments, and bring the jet back to base.

Measured in the simulator at half internal fuel alongside the two aircraft it draws from (all XF-15 inputs are estimates):

| | XF-15 Altair (fictional) | F-15C | F-22A |
|---|---|---|---|
| Thrust-to-weight | 1.81 | 1.31 | 1.32 |
| Top speed (sea level) | 469 m/s (Mach 1.38) | 405 m/s (Mach 1.19) | 400 m/s (Mach 1.18) |
| Top speed (optimal altitude) | Mach 2.69 at 15 km | Mach 2.50 at 11 km | Mach 2.03 at 11 km |
| Sea-level climb rate | 422 m/s | 255 m/s | 305 m/s |
| Roll rate at 250 m/s | 227°/s | 170°/s | 173°/s |
| Pitch-up in 1.5 s at 90 m/s | 36° | 27° | 23° |
| Sustained turn (Mach 0.85, sea level) | 17.4°/s | 17.5°/s | 17.5°/s |
| Takeoff roll | 228 m | 287 m | 306 m |

All three aircraft are G-limited to 9 g, so sustained high-speed turn rates stay close even with the extra thrust.

## Quality levels

Sortie detects your GPU and selects a quality tier automatically, and you can switch tiers anytime under **Settings > Graphics**. Lighting, atmospheric haze, and color balance stay consistent across every tier; only geometric and shader detail scale.

<table>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/potato_dark.jpg">
  <img src="docs/media/potato_light.jpg" width="400" alt="An F-16C in the chase view on Low quality, with softer clouds and plainer ground" />
</picture>
<br><sub><b>Low (Potato)</b>: 45 draw calls, 117,482 triangles</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/high_dark.jpg">
  <img src="docs/media/high_light.jpg" width="400" alt="The same view on High, with detailed clouds and sharper ground" />
</picture>
<br><sub><b>High</b>: 84 draw calls, 277,641 triangles</sub>
</td>
</tr>
</table>

Medium sits between Low and High. Counts above are for this chase view at 1280 × 720.

## Install

Prebuilt downloads are published on the [latest release](https://github.com/atharvajshinde/Sortie/releases/latest) page and linked from the [Sortie website](https://atharvajshinde.github.io/Sortie/).

- **Windows 10 and 11:** Download and run the `-setup.exe` installer (or grab the offline `.zip` archive). Choose any folder with **Browse**, or paste its path. It installs per-user with no administrator privileges and self-updates via delta patches under **Settings > Updates**. The binary is unsigned, so Windows SmartScreen may warn you: click **More info**, then **Run anyway**.
- **Linux:** Download the `-setup` installer, `.tar.zst` archive, `.deb`, `.AppImage`, or `.flatpak`. The setup binary and `.tar.zst` archive self-update in place inside Sortie; distro packages notify you and link to the release page.
- **Android (experimental):** Requires Android 8 or newer. APKs are built in [GitHub Actions](https://github.com/atharvajshinde/Sortie/actions/workflows/android.yml) (GitHub sign-in required to download artifacts). Left thumb flies, right thumb controls throttle and weapons, dragging looks around, and gamepads are supported. Quality defaults to Low; Medium, High, and terrain packs can be enabled in **Settings > Graphics**.

### Building from source

You need a recent stable [Rust](https://rustup.rs) toolchain, a C compiler, and CMake. SDL2 is compiled from source automatically.

<details open>
<summary><b>Arch and derivatives</b></summary>

```sh
sudo pacman -S --needed base-devel rust cmake mesa libx11 libxext libxrandr \
    libxcursor libxi libxfixes libxss wayland wayland-protocols libxkbcommon \
    alsa-lib libpulse
```

</details>

<details>
<summary><b>Debian and Ubuntu</b></summary>

Install Rust via [rustup](https://rustup.rs), then install the system libraries:

```sh
sudo apt install build-essential cmake libegl1-mesa-dev libgl1-mesa-dev \
    libgles2-mesa-dev libx11-dev libxext-dev libxrandr-dev libxcursor-dev \
    libxi-dev libxfixes-dev libxss-dev libwayland-dev wayland-protocols \
    libxkbcommon-dev libdrm-dev libgbm-dev libudev-dev libdbus-1-dev \
    libasound2-dev libpulse-dev
```

</details>

Clone and run:

```sh
git clone https://github.com/atharvajshinde/Sortie.git
cd Sortie
cargo run --release -p sortie-app
```

SDL2 only compiles backends whose development headers are present at build time. If Sortie launches without a window or audio, double-check the package list above and rebuild.

To build installable packages with desktop entries:

| Platform | Command |
|---|---|
| Arch | Copy [`packaging/PKGBUILD`](packaging/PKGBUILD) into an empty directory and run `makepkg -si` |
| Debian, Ubuntu, Raspberry Pi OS | `packaging/package.sh deb`, then `sudo apt install ./target/dist/sortie_*.deb` |
| Generic Linux | `packaging/package.sh setup archive` (writes installer, delta files, and `.tar.zst` to `target/dist/`) |
| Windows 10 and 11 | `powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1` (requires Visual Studio C++ build tools and Python 3; outputs `sortie-*-setup.exe`, delta files, and offline `.zip` to `target\dist\`) |

## Terrain packs

Optional HD Terrain Packs sharpen ground detail on Medium and High. They are purely visual: missions, replays, and online play remain identical with or without them, and players with different packs installed can fly together.

| Pack | Contents | Download size |
|---|---|---|
| HD Terrain: Sierra | 2.5–5 m elevation, 1.25–2.5 m orthoimagery, 2,276 real buildings | 883 MB |
| HD Terrain: Nordland | 2.5–5 m elevation, 3,678 real buildings (no orthoimagery) | 101 MB |

Open **Settings > Packs** in-game to compare before/after views and start a download. Downloads run in the background, support cancel and resume, and never start without clicking **Download**. Packs are hosted on the [`packs-1`](https://github.com/atharvajshinde/Sortie/releases/tag/packs-1) release.

To install a pack you already downloaded, drag and drop the `.sortiepack` file onto the game window, place it in the folder opened from **Settings > Packs**, or run:

```sh
sortie --install-pack hd-terrain-sierra.sortiepack
```

Damaged or incomplete packs are rejected with a diagnostic message. You can enable or disable installed packs at any time in **Settings > Packs**.

## First flight

**First flight** spawns you airborne to practice turns, climbs, and G-loads. **Training sortie** covers a complete takeoff and landing:

1. Open **Fly** and select **Training sortie**. You start lined up on runway 34.
2. Hold `Shift` for full throttle (afterburner lights past 75%).
3. At 150 knots pull back with `S`. Once climbing, press `G` to retract the landing gear.
4. Follow the yellow HUD diamond north through the gate, then return to base. When the diamond is off-screen, a yellow arrow points the way.
5. Press `G` to extend gear, touch down below 160 knots, and hold `K` for wheel brakes.

**Cold start** begins on the apron with everything dark. An on-screen checklist names each step and an orange ring highlights the switch:

1. Battery on.
2. Starter on; wait for 20% RPM.
3. Fuel on; wait for idle RPM.
4. Generator on; displays run self-tests and come online.
5. Exterior lights on, canopy closed, taxi light on. Ground crew pulls the chocks.
6. Release the parking brake. Follow the marshaller's signals and the blue taxi line to the runway below 15 m/s (slower in turns).

After landing, taxi back to your stand and let the marshaller bring you to a stop.

Pressing `I` steps through startup automatically (everything except the parking brake). Introducing fuel too early causes a hung start: cut fuel and crank again. Choose **Start parked and cold** in free flight to start cold on any map.

Choose **Watch the flight** from the pause menu or post-mission debrief to replay the flight from any camera with speed controls and pause.

Press `H` in flight for a key reference. In free flight, `R` restarts in the air and `T` restarts on the runway; in missions both restart the mission.

## Training

**Training** in the main menu guides you from **Assisted** (the game handles switches you don't touch) to **Full** (every system is manual). Each jet has its own syllabus and logbook record.

| Phase | Focus | Qualification earned |
|---|---|---|
| First flights | Turning, climbing, takeoff, and landing (Assisted) | Student pilot |
| Know your jet | Aircraft orientation, cold start, electrics, fuel, navigation, and emergencies; each completed topic hands its switches over to you | Systems trained |
| Fight | Radar, cannon, heat-seeking and radar missiles, bombing, missile defense, and ECM jammer | Combat trained |
| On your own | Six lessons repeated in Full manual mode (five in the XF-15), followed by a check flight | Qualified |

Because the XF-15 Altair is unarmed, its third phase (**Fast and high**) replaces **Fight** with *Racing the Moon*.

- **Scoring:** Each lesson is scored out of 100 based on time, touchdown quality, fuel, damage, and hints used. Best scores are saved, and the debrief explains where points were lost.
- **Check flight:** A full sortie with no hints or checklists: cold start, takeoff, an aircraft-specific task, an in-flight fault, and a safe landing. Losing the jet fails the check.
- **No progression locks:** Every lesson is playable immediately from **Training** or **Fly**.
- **Logbook:** Tracks your overall rank alongside per-aircraft hours, landings, losses, completed lessons, and scores.

## Combat and campaign

The 15 combat missions span Sierra Nevada and Nordland, covering valley intercepts, base defense, convoy strikes, escorting damaged wingmen home, low-altitude fjord runs, raids among the Lofoten peaks, and anti-ship strikes against the Nordland warship.

**Campaign** strings ten of those fights together across both maps with a pool of five aircraft. Lost jets are not replaced, and failed sorties must be reflown until either the campaign is won or you run out of airframes.

## Play online

Select **Online** from the main menu:

- **Host a game** configures the map, time of day, game mode (free-for-all, teams, or duel), and AI pilot count. You fly in the match you host.
- LAN games appear automatically in the browser; for remote servers, join directly by address.
- Hosting over the internet requires forwarding **UDP port 47600** to the host machine.
- Pick your jet and loadout directly on the lobby screen.
- Players spawn either airborne or engines-running on opposite ends of the runway (AI pilots always spawn in the air). Runway spawns have invulnerability until you roll, fire, or 20 seconds elapse.
- Landing and holding brakes on the airfield refuels, rearms, and repairs your jet after 12 seconds.
- All players must run the same version of Sortie.

To run a dedicated headless server (`sortie-server --help` lists all options):

```sh
cargo run --release -p sortie-net --bin sortie-server -- --start runway
```

## Controls

| Key | Action | Key | Action |
|---|---|---|---|
| `W` `S` | Pitch down, pitch up | `Space` / Left click | Fire cannon |
| `A` `D` | Roll left, roll right | `Enter` / Right click | Launch missile or drop bomb |
| `Q` `E` | Rudder and nosewheel steering | `X` | Drop flare and chaff |
| `Shift` `Ctrl` | Throttle up, down | `Tab` | Cycle target |
| `G` `B` `K` | Gear, airbrake, wheel brakes | `N` `M` | Master arm, weapon mode |
| `I` | Auto-start or execute next checklist step | `Z` | Parking brake |
| `0` | Cycle taxi light, landing light, off | `O` | Open/close canopy (on ground) |
| `Alt` | Toggle/hold cockpit switch pointer | `C` / Middle mouse | Hold and move the mouse to look round; tap to look ahead |
| `1` `2` `3` | Cockpit, chase, flyby camera | `4` | Padlock: keep the target in view |
| Mouse | Bank (sideways) and pull (forward) | `L` | Auto look on or off |
| `U` | Hold for online scoreboard | `Y` | Online chat |
| `Backspace` | Hold 0.5 s to eject | `9` | Autopilot (altitude & heading hold) |
| `H` | Toggle in-flight key hints | `Esc` | Pause |

- **Clickable cockpits:** Left-click switches forward/on, right-click back/off, scroll wheel turns rotary knobs, and click red switch guards first to lift them. Hover labels identify each control, and bezel buttons switch MFD pages. Everything works in multiplayer too.
- **Systems realism:** Set **Settings > Interface > Cockpit systems** to *Assisted* (default) or *Full*. When a fault occurs, a checklist card appears and `I` executes the next step. Optional **Random failures** can be enabled for single-player flights.
- **HUD style:** **Simple** (the default) shows speed, altitude, throttle, ammunition and flares in a corner, with the gun cross, lead mark, target box and missile warning on the picture. **Tactical** shows the full flight data, and **Minimal** keeps to the cues of the real F-16 HUD. Change it under **Settings > Interface**.
- **Cinema mode:** **Settings > Graphics > Cinema mode** shows the flight as a film camera would: a wide, slightly bent lens, stronger glare, dark plain colors, and light grain. It is off by default. Target marks and cockpit switches stay where you see them.
- **HUD glass:** In the F-16C and F-22A the pane mirrors the sky behind you and your helmet. **Settings > Graphics > HUD glass** has **Real**, **Clear** and **Off**.
- **Pilot view and mouse flight:** The view moves only when you move it. Hold `C` or the middle mouse button and move the mouse to look round. The view stays where you leave it, and a left click there works the switch under the pointer. Tap `C` to look ahead again. `L` turns on **Auto look**, with which the pilot's head follows threats by itself (**Settings > Pilot**). Under **Settings > Pilot**, you can adjust the speed of the mouse, switch from the turn ring to a virtual stick, disable mouse steering, or turn off the pre-crash **Last seconds** view.
- **Rebinding:** Press `F2` at any time to inspect or rebind controls.

<details>
<summary><b>Playing your own music</b></summary>

Sortie ships no music, but includes a built-in player for your own WAV or MP3 files. Drag tracks onto the game window or drop them in your music directory, then press `F4`:

- **Linux:** `~/.config/sortie/music` (or `$XDG_CONFIG_HOME/sortie/music`)
- **Windows:** `%APPDATA%\sortie\music`

In flight, `P` plays/pauses and `,` / `.` skip tracks. The player supports volume, playback speed (50–150%), shuffle, and repeat, and automatically ducks music during warning tones or missile alerts. Tracks may be up to 20 minutes long (~10 MB RAM per minute).

</details>

## Proof

### Flight model validation

An automated flight-test suite flies every real fighter at combat weight and compares simulated performance against published or estimated targets (in parentheses). Measurements below are at sea level unless noted:

| Metric | F-16C | F-15C | F/A-18C | F-22A | F-35A | Tejas Mk 1 |
|---|---|---|---|---|---|---|
| Top speed (sea level) | 404 m/s, Mach 1.19 (408) | 405 m/s, Mach 1.19 (408) | 365 m/s, Mach 1.07 (367*) | 400 m/s, Mach 1.18 (405*) | 366 m/s, Mach 1.08 (360) | 342 m/s, Mach 1.01 (345*) |
| Top speed (12 km) | 580 m/s, Mach 1.97 (590) | 737 m/s, Mach 2.50 (737) | 531 m/s, Mach 1.80 (531) | 597 m/s, Mach 2.02 (590) | 479 m/s, Mach 1.62 (472) | 452 m/s, Mach 1.53 (472) |
| Climb rate | 266 m/s (255) | 254 m/s (254) | 224 m/s (228) | 304 m/s (315*) | 203 m/s (203*) | 167 m/s (170*) |
| Stall speed | 59.9 m/s (62.2) | 57.5 m/s (59.4*) | 65.4 m/s (67.6*) | 59.4 m/s (59.0*) | 68.4 m/s (69.0*) | 54.4 m/s (54.5*) |
| Takeoff roll | 457 m (520) | 287 m (275) | 384 m (430*) | 306 m (330*) | 453 m (480*) | 402 m (420*) |
| Sustained turn (Mach 0.85) | 17.6°/s | 17.5°/s | 14.5°/s | 17.5°/s | 14.3°/s | 15.5°/s |

- Targets marked `*` are estimates derived from our lift curves or widely cited unofficial figures; the rest are published numbers.
- Automated tests enforce ±5% on speed, climb, and stall speed, and ±15% on takeoff roll.
- Per-aircraft references and `estimated` flags live in `data/aircraft/<jet>/aircraft.ron`.

### What is estimated

Cockpit switch labels, positions, and top-level behavior follow publicly available photographs and manuals. Because detailed internal avionics and subsystems data for modern fighters is not public, pressures, flow rates, temperatures, startup timings, radar detection ranges, and most internal component locations are estimates, explicitly marked as such in `data/aircraft/<jet>/systems.ron`. Sortie is a game and does not claim to be a real-world training device.

### Online play on a degraded connection

Simulated 10-minute match with 10 clients and 22 AI pilots under 40 ms one-way latency (80 ms RTT) and 2% packet loss:

| Metric | Result |
|---|---|
| 99th-percentile position error on other jets within 10 km | < 0.07 m |
| Client updates requiring local reconciliation | 0.5% |
| Bandwidth per player | 251 kbit/s down, 56 kbit/s up |

### Frame cost

Frames per second of 1.0 with the default settings at 1920 × 1080, measured on a Core i5-1235U with Intel Iris Xe:

| Flight | Low (Potato) | Medium | High |
|---|---|---|---|
| Large fight | 110 to 114 | 86 to 89 | 61 to 64 |
| Low and fast | 104 to 144 | 89 to 92 | 56 to 62 |
| Normal flight | 126 to 127 | 93 to 94 | 58 to 65 |
| Low and fast in a storm | not measured | not measured | 33 to 42 |

Full CPU + GPU frame time at 1280 × 720 (60 fps budget = 16.7 ms), measured on the same laptop on 23 December 2026, before 1.0:

| Scene | Quality | Intel Iris Xe | Software (Mesa llvmpipe) |
|---|---|---|---|
| Chase view | Low (Potato) | 3.6 ms | 25.8 ms |
| 16 jets in formation | Low (Potato) | 4.3 ms | 23.3 ms |
| Cockpit on runway | Low (Potato) | 6.1 ms | 37.4 ms |
| Chase view | High | 5.9 ms | 125 ms |
| 16 jets in formation | High | 7.1 ms | 208 ms |
| Cockpit on runway | High | 8.8 ms | 303 ms |

On the active airbase with ground crew (Intel Iris Xe, 1280 × 720):

| Scene | Low (Potato) | Medium | High |
|---|---|---|---|
| F-16C cockpit on stand | 4.1 ms | 5.6 ms | 7.4 ms |
| F-15C during cold start | 4.0 ms | 6.2 ms | 7.2 ms |
| Along the flight line | 3.7 ms | 5.6 ms | 7.6 ms |
| Into open hangar | 3.0 ms | 3.7 ms | 6.3 ms |
| F-22A cockpit on runway | 4.5 ms | 5.3 ms | 7.2 ms |
| F-35A cockpit on runway | 4.4 ms | 5.1 ms | 7.0 ms |
| F-22A chase view | 3.2 ms | 3.4 ms | 6.2 ms |
| F-35A chase view | 3.3 ms | 5.0 ms | 6.0 ms |

> **Not yet benchmarked:** Raspberry Pi 5, Steam Deck, older Intel UHD/HD GPUs, and internet multiplayer across separate physical machines. Pure CPU rendering (`llvmpipe`) is for headless testing and does not reach 60 fps.

## Development

Developer tasks are run with [`just`](https://github.com/casey/just); linting also uses [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny). Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening a pull request and [`DESIGN.md`](DESIGN.md) for interface rules.

| Command | Description |
|---|---|
| `just build` | Release build of the entire workspace |
| `just test` | Run the full test suite |
| `just lint` | Check formatting, `clippy` (`-D warnings`), and `cargo-deny` rules |
| `just golden` | Compare rendered scenes against golden images on `llvmpipe` (GL and GLES) |
| `just shots` | Render headless reference screenshots into `target/shots/` |
| `just bench` | Run the frame-time benchmark |

<details>
<summary><b>Repository layout</b></summary>

| Path | Contents |
|---|---|
| `crates/sortie-core` | Shared primitives: logging, frame stats, RNG, weather and sky data |
| `crates/sortie-sim` | 120 Hz flight model, weapons, damage, systems, sensors, and AI (no graphics) |
| `crates/sortie-gl` | OpenGL 3.3 / GLES 3.0 abstraction (the only crate with `unsafe` GL calls) |
| `crates/sortie-render` | Renderer, atmosphere, HUD, cockpit displays, and menu UI |
| `crates/sortie-terrain` | Terrain baking, LOD tree, and HD pack streaming |
| `crates/sortie-assets` | Aircraft and scenery glTF/mesh loading |
| `crates/sortie-input` | Devices, bindings, mouse aim, and calibration |
| `crates/sortie-audio` | Synthesized engine/cockpit/radio audio and music player |
| `crates/sortie-script` | Lua mission runtime and training engine |
| `crates/sortie-net` | Multiplayer protocol, client sync, and headless `sortie-server` |
| `crates/sortie-fetch` | Resumable HTTPS downloads with byte ranges, progress, and cancel |
| `crates/sortie-update` | Delta update manifests, staging, and crash-safe swap/rollback |
| `crates/sortie-setup` | Graphical installer, uninstaller, release packer, and swap helper |
| `crates/sortie-tools` | Asset baking, validation, headless screenshots, and golden checks |
| `crates/sortie-app` | Main game binary |
| `crates/sortie-android` | Shared library entry point loaded by the Android wrapper |
| `data/` | Shaders, aircraft specs/models, terrain data, fonts, and missions |
| `tests/` | Integration tests and golden reference images |
| `android/` | Android build wrapper and manifest |
| `packaging/` | Installers, delta packager, `.deb`, AppImage, Flatpak, Arch `PKGBUILD`, Windows installer |
| `website/` | Project landing page |
| `docs/media/` | README screenshots and logos |

</details>

## Credits

Sierra terrain uses public-domain US Geological Survey data. Nordland uses elevation from Kartverket, imagery from EOxCloudless (modified Copernicus Sentinel data 2016), and land cover from ESA WorldCover, all CC BY 4.0 and adapted for Sortie. The Himalayas use the same imagery and land cover, with heights produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved. Those heights are under the free [Copernicus DEM licence](assets/CREDITS.md#terrain-data-himalayas), not CC BY. Optional HD Terrain Packs incorporate USA Structures and N50 building footprints (CC BY 4.0).

The airframes are derived from CC0 models by `mgg8`. The pilot helmet is adapted from Chenzoss and the ejection seat from LM3D (both CC BY 4.0). UI and cockpit lettering uses [B612](https://github.com/polarsys/b612). Full author, license, and source attributions are listed in [`assets/CREDITS.md`](assets/CREDITS.md).

Sortie was inspired by Linux Air Combat, but is an independent project sharing no code, assets, file formats, or network protocol with it. See [`NOTICE`](NOTICE).

Sortie is an independent project, not affiliated with or endorsed by any aircraft manufacturer or armed force. Aircraft names and trademarks belong to their owners and are used only to identify the aircraft.

## License

Dual-licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT License](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Sortie by you, as defined in the Apache-2.0 license, is dual-licensed as above without any additional terms or conditions.
