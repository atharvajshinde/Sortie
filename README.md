<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/logo_dark.svg">
  <img src="docs/media/logo_light.svg" width="300" alt="Sortie" />
</picture>

**A free, open-source modern jet combat simulator for Linux, built to look good on slow computers.**

[![Rust: 2024 edition](https://img.shields.io/badge/Rust-2024%20edition-a3265e?style=flat-square)](Cargo.toml)
[![Graphics: OpenGL 3.3 or GLES 3.0](https://img.shields.io/badge/graphics-GL%203.3%20%7C%20GLES%203.0-4a5650?style=flat-square)](PLAN.md)
[![Flight model: 120 Hz](https://img.shields.io/badge/flight%20model-120%20Hz-4a5650?style=flat-square)](#proof)
[![Status: early development](https://img.shields.io/badge/status-early%20development-923e00?style=flat-square)](#where-it-stands)
[![Licence: MIT or Apache-2.0](https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-4a5650?style=flat-square)](#licence)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero_dark.jpg">
  <img src="docs/media/hero_light.jpg" width="820" alt="Four F-16Cs with afterburners lit, trailing smoke over the airbase and the mountains" />
</picture>

<sub>The opening airshow, drawn by the game. Every picture here is a screenshot on High unless it says otherwise.</sub>

[Install](#install) · [First flight](#first-flight) · [Online](#play-online) · [Controls](#controls) · [Proof](#proof) · [Roadmap](PLAN.md)

</div>

Fly an F-16C, F-15C, F/A-18C, F-22A or F-35A over 164 x 164 km of the real Sierra Nevada or of the Norwegian coast around Bodø, built from
survey heights and satellite pictures. Each jet has its own flight model, fly-by-wire controls, a working 3D cockpit, a cannon and heat-seeking
missiles. There is also one jet that never existed, the [XF-15 Altair](#the-jet-that-never-was), for free flight and one mission of its own.

Sortie is written from scratch in Rust. It targets 60 fps on old Intel graphics, a Raspberry Pi 5 or a Steam Deck. That
is the goal, and those machines have [not been measured yet](#frame-cost).

## Where it stands

| Works today | Not yet |
|---|---|
| **Five jets**: F-16C, F-15C, F/A-18C, F-22A and F-35A, with afterburner, exhaust nozzles that open and close, stall protection, moving gear, flaps and airbrakes. In the twins each engine runs, fails and is hit on its own. The last two carry their weapons inside, behind doors that open to fire. **A sixth is fictional**: the unarmed XF-15 Altair | |
| **A cockpit for each jet in which every control does something.** Behind the switches run electrics, fuel, hydraulics, cabin air and oxygen, engines, flight computer, navigation, radios, radar, defence and stores. Parts break by the place of a hit or by wrong handling, lamps and a voice tell you, and a card has the checklist. [Much inside is an estimate](#what-is-estimated) | Vehicles that move on roads, bombs that follow the laser, typing a frequency in the F-35A |
| **Combat** against AI in every jet: 20 mm cannon, AIM-9 and AIM-120 missiles, flares, chaff and battle damage. Mk 82 bombs and a range to drop them on | |
| **Stealth**: radars find the F-22A and F-35A late from ahead, sooner from the side, and at once with their weapon doors open. [The ranges are estimates](docs/radar-plan.md) | |
| **31 missions**: 15 training flights, 15 fights over two maps and a race with an eclipse, plus free flight | |
| **Spoken radio calls**: your wingman or a controller calls missiles, bandits by the clock, kills and low fuel, and an instructor reads out the hints of the training flights. With subtitles, a volume slider and a switch. The voices are computer-made | The checklists are not read out |
| **Two maps**: the Sierra Nevada, and Nordland with open sea, fjords and the end of the Lofoten islands. Gullies, rock, grass, roads and streams hold up close to the ground | |
| **[Terrain packs](#terrain-packs)** for Medium and High: the measured shape of the ground every 2.5 to 5 m and the real buildings, for both maps | Aerial photographs for Nordland |
| **Ships off Nordland**: cargo ships, fishing boats and a warship sail fixed courses with wakes, and with lamps when the sun is low. They are solid. Bombs and the gun can sink them, and every player online sees the same. **The warship shoots back** when it is hit, and in one mission from the start: a radar missile out to 11 km and two fast guns inside 1.5 km. Low water, chaff and a turn across it are the way past ([ranges are estimates](docs/decisions.md)) | |
| **Cold start and taxi**: battery to generator by hand or by one key, one engine of a twin after the other, and a line to the runway | |
| **An airbase at work**: a ground crew pulls the chocks and guides you out and back in with real marshalling signals. Up to 20 people look after jets, carry tools and stand guard. Jets, vehicles and buildings are solid, and hitting them does damage by speed | Lamps shine through things at night: jets cast no shadow under them |
| **Crashes with a cause**: legs fold, bellies scrape, wings, tails and noses break off and stay where they fall, wrecks tumble and burn. A gentle landing without wheels can be survived. When nothing helps any more, you see the last seconds from the cockpit, then all goes dark | The middle of a jet never breaks in two |
| **Ejection seat** with the published limits of the real one. You watch your parachute from outside, and computer pilots eject too. The debrief says whether you lived | You cannot steer the parachute |
| **Campaign**: ten fights over the Sierra and Nordland in a row with five aircraft to lose | |
| **Online**: free for all, teams or duel, on a local network or by address, with computer pilots. The whole cockpit works there too | A list of servers on the internet |
| **Hangar** with up to five loadouts, five liveries for each jet (four for the XF-15), and moving parts | |
| **Input** from keyboard, mouse, gamepad or joystick, all rebindable | |
| **Weather and night**: five kinds of weather up to a thunderstorm with rain and lightning, clouds that hide jets, true stars and moonlight. At night the lamps of the base, landing lights and afterburners light jets and people, and people cast shadows | |
| **Air you can see and hear**: vapour cones and sonic booms at Mach 1, wing vapour in hard turns, contrails, dust and spray under low passes, vivid or realistic (Settings > Graphics) | |
| **Others are heard too**: launches and guns of enemies, wingmen and ships, fainter from afar and as late as sound travels | |
| **A lower 3D resolution** is stretched to the screen with AMD's FSR 1, by itself on Low when frames run late (Settings > Graphics > 3D resolution) | |
| **A jet you can feel**: the runway shakes the view and rumbles under the wheels, the afterburner kicks in, rough air buffets (Settings > Interface > Camera shake) | |

## Pictures

<table>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cockpit_dark.jpg">
  <img src="docs/media/cockpit_light.jpg" width="400" alt="View from the F-16C cockpit, with the HUD, radar and stores displays" />
</picture>
<br><sub>The F-16C cockpit. Its displays read live data from the simulation.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/afterburner_dark.jpg">
  <img src="docs/media/afterburner_light.jpg" width="400" alt="Two F-16Cs banking away with glowing exhaust nozzles" />
</picture>
<br><sub>Afterburner. It lights above 75% throttle.</sub>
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
<br><sub>The hangar, where you choose what hangs under the wings.</sub>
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
<br><sub>The end of the Lofoten islands, across the water from the base.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f15c_dark.jpg">
  <img src="docs/media/f15c_light.jpg" width="400" alt="Three F-15Cs with lit afterburners in a low sun" />
</picture>
<br><sub>The F-15C, in the airshow.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/fa18c_dark.jpg">
  <img src="docs/media/fa18c_light.jpg" width="400" alt="Four F/A-18Cs in formation, banked to show their undersides" />
</picture>
<br><sub>The F/A-18C, in the airshow.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f15c_cockpit_dark.jpg">
  <img src="docs/media/f15c_cockpit_light.jpg" width="400" alt="View from the F-15C cockpit, with three mirrors and two columns of engine gauges" />
</picture>
<br><sub>The F-15C cockpit, with a gauge for each engine.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/fa18c_cockpit_dark.jpg">
  <img src="docs/media/fa18c_cockpit_light.jpg" width="400" alt="View from the F/A-18C cockpit, with two displays, a keypad and a compass between them" />
</picture>
<br><sub>The F/A-18C cockpit, with more on screens and less on dials.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f22a_dark.jpg">
  <img src="docs/media/f22a_light.jpg" width="400" alt="Four F-22As in formation, banked to show their undersides" />
</picture>
<br><sub>The F-22A, in the airshow.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f35a_dark.jpg">
  <img src="docs/media/f35a_light.jpg" width="400" alt="Four F-35As in formation, banked to show their undersides" />
</picture>
<br><sub>The F-35A, in the airshow.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f22a_cockpit_dark.jpg">
  <img src="docs/media/f22a_cockpit_light.jpg" width="400" alt="View from the F-22A cockpit, with a HUD and three large displays" />
</picture>
<br><sub>The F-22A cockpit.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/f35a_cockpit_dark.jpg">
  <img src="docs/media/f35a_cockpit_light.jpg" width="400" alt="View from the F-35A cockpit, with one wide display and no HUD glass" />
</picture>
<br><sub>The F-35A cockpit. It has one wide display, and its HUD symbols are in the helmet.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/switches_dark.jpg">
  <img src="docs/media/switches_light.jpg" width="400" alt="Looking down at the consoles of the F-15C, with an orange ring round the battery switch" />
</picture>
<br><sub>A cold F-15C. The ring marks the switch that is due.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/stand_dark.jpg">
  <img src="docs/media/stand_light.jpg" width="400" alt="View from the F-15C on the apron, with a saluting crew chief, a marshaller behind and a blue line that leads to the runway" />
</picture>
<br><sub>Started: the crew chief salutes and the marshaller takes over.</sub>
</td>
</tr>
<tr>
<td width="50%">
<img src="website/media/livery_display.webp" width="400" alt="F-16C in orange, white and green" />
<br><sub>F-16C in the display team livery.</sub>
</td>
<td width="50%">
<img src="website/media/livery_aggressor.webp" width="400" alt="F/A-18C in brown and sand camouflage" />
<br><sub>F/A-18C as an aggressor.</sub>
</td>
</tr>
<tr>
<td width="50%">
<img src="website/media/livery_leader.webp" width="400" alt="Grey F-15C with green and yellow tail fins" />
<br><sub>F-15C of a squadron leader.</sub>
</td>
<td width="50%">
<img src="website/media/livery_black.webp" width="400" alt="F-16C in black" />
<br><sub>F-16C in night black.</sub>
</td>
</tr>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/belly_dark.jpg">
  <img src="docs/media/belly_light.jpg" width="400" alt="An F-16C slides along the runway on its belly" />
</picture>
<br><sub>A landing without wheels.</sub>
</td>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/wreck_dark.jpg">
  <img src="docs/media/wreck_light.jpg" width="400" alt="The wreck of an F-16C burns beside the airbase" />
</picture>
<br><sub>A wreck stays where it came to rest.</sub>
</td>
</tr>
</table>

## The jet that never was

**The XF-15 Altair is fictional.** No such aircraft was ever planned or built. It is our idea of an experimental F-15 with
two engines of the F-22's class, canards ahead of the wing and round nozzles that swing up to 20 degrees every way. The idea
comes from NASA's F-15 ACTIVE, a real research jet.

<table>
<tr>
<td width="50%">
<img src="website/media/xf15_standard.webp" width="400" alt="XF-15 in midnight blue with a constellation in white lines and one gold star" />
<br><sub>First Magnitude: the constellation Aquila, its stars in their true places, with Altair in gold.</sub>
</td>
<td width="50%">
<img src="website/media/xf15_metal.webp" width="400" alt="XF-15 in bare metal with heat stains round the engines" />
<br><sub>Bare metal.</sub>
</td>
</tr>
<tr>
<td width="50%">
<img src="website/media/xf15_test.webp" width="400" alt="XF-15 in white with orange wing tips and fins" />
<br><sub>Test colours.</sub>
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

Its cockpit has no weapon controls. A screen shows the canards and nozzles instead, and a plate on the left gives its name and number.

Pick it in the Hangar, or start with `cargo run --release -p sortie-app -- --aircraft xf15`. It carries no weapons and is for
free flight: other missions, dogfights and online games do not take it.

It has one mission of its own, **Racing the moon**. The moon's shadow crosses the Sierra at Mach 2.05. You start ahead of it, let it
catch you, stay in the total eclipse for 74 seconds and land. This eclipse is fictional, and its shadow is about 20 times narrower
than a real one. For music, put a song of your own with "on the floor" in its name into the game's music folder: the sun goes out on
its first drop.

Measured in the simulator with half its fuel, beside the two jets it borrows from. Its inputs are estimates, so these figures
say how the game flies it and nothing about a real aircraft:

| | XF-15 (fictional) | F-15C | F-22A |
|---|---|---|---|
| Thrust to weight | 1.81 | 1.31 | 1.32 |
| Top speed at sea level | 469 m/s, Mach 1.38 | 405 m/s, Mach 1.19 | 400 m/s, Mach 1.18 |
| Top speed at its best height | Mach 2.69 at 15 km | Mach 2.50 at 11 km | Mach 2.03 at 11 km |
| Climb rate at sea level | 422 m/s | 255 m/s | 305 m/s |
| Roll rate at 250 m/s | 227 degrees/s | 170 degrees/s | 173 degrees/s |
| Nose up in 1.5 s at 90 m/s | 36 degrees | 27 degrees | 23 degrees |
| Turn it can hold at Mach 0.85, sea level | 17.4 degrees/s | 17.5 degrees/s | 17.5 degrees/s |
| Take-off roll | 228 m | 287 m | 306 m |

It does not turn tighter than the others at speed: all of them stop at 9 g.

## One game, three quality levels

Sortie picks a level for your graphics chip, and you can change it in the settings. The sun, haze and colours stay the
same. Only the detail changes.

<table>
<tr>
<td width="50%">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/potato_dark.jpg">
  <img src="docs/media/potato_light.jpg" width="400" alt="An F-16C in the chase view on Potato, with simple round clouds" />
</picture>
<br><sub><b>Potato</b>: 45 draw calls, 117,482 triangles</sub>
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

Medium sits between them. The counts are for this view at 1280 x 720, measured on 22 December 2026.

## Install

**Windows 10 and 11:** download the `-setup.exe` file from the [latest release](https://github.com/atharvajshinde/Sortie/releases/latest)
and run it (or grab the offline `.zip` archive if you have no internet connection). It needs no administrator rights and
installs for your user account only. Future updates run inside Sortie (**Settings > Updates**) and download only changed
files. It is not signed, so Windows may warn about it: choose **More info**, then **Run anyway**.

**Linux:** download the `-setup` binary, `.tar.zst` archive, `.deb`, `.AppImage` or `.flatpak` from the
[latest release](https://github.com/atharvajshinde/Sortie/releases/latest). The setup binary and `.tar.zst` archive
self-update in place inside Sortie; managed packages notify and open the release page.

**Android, on trial:** phones and tablets with Android 8 or newer. There is no release yet: the
[Android builds](https://github.com/atharvajshinde/Sortie/actions/workflows/android.yml) hold the app, for those signed in to GitHub. The left thumb
flies, the right one has the throttle and the weapons, a drag looks round, and a gamepad works too. Quality starts at Low;
Medium and High are under **Settings > Graphics**, and packs work with them.

Version 0.7.0 has everything described here; the latest release may be older. The rest of this section is for building the game yourself.

You need a recent stable [Rust](https://rustup.rs), a C compiler and CMake. SDL2 is built for you.

Sortie opens with an airshow to a song that it cannot include. The first start says which one it is and which folder your
own copy goes in, or lets you play without it.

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

Install Rust through [rustup](https://rustup.rs), then:

```sh
sudo apt install build-essential cmake libegl1-mesa-dev libgl1-mesa-dev \
    libgles2-mesa-dev libx11-dev libxext-dev libxrandr-dev libxcursor-dev \
    libxi-dev libxfixes-dev libxss-dev libwayland-dev wayland-protocols \
    libxkbcommon-dev libdrm-dev libgbm-dev libudev-dev libdbus-1-dev \
    libasound2-dev libpulse-dev
```

</details>

Then get the game and start it:

```sh
git clone https://github.com/atharvajshinde/Sortie.git
cd Sortie
cargo run --release -p sortie-app
```

SDL only includes the display and sound systems whose development packages are installed. If there is no window or no
sound, check the list above and build again.

To install it with a menu entry instead:

| System | How |
|---|---|
| Arch | Copy [`packaging/PKGBUILD`](packaging/PKGBUILD) into an empty folder and run `makepkg -si` there |
| Debian, Ubuntu, Raspberry Pi OS | `packaging/package.sh deb`, then `sudo apt install ./target/dist/sortie_*.deb` |
| Any other | `packaging/package.sh setup archive` makes the setup program, delta manifest/files and `.tar.zst` archive in `target/dist/` |
| Windows 10 and 11 | `powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1` makes `sortie-*-setup.exe`, the delta manifest/files and an offline `.zip` in `target\dist\`. It needs Visual Studio's C++ tools and Python 3 as well. Whoever installs the game needs none of this |

## Terrain packs

A pack adds detail to the ground of one map on Medium and High. It changes only the picture: missions, films and online games are the same
with and without it, and players with and without one can fly together. The game is complete without packs.

| Pack | Adds | Size |
|---|---|---|
| HD Terrain: Sierra | Heights every 2.5 to 5 m, aerial photographs with 1.25 to 2.5 m to the pixel, 2,276 real buildings | 883 MB |
| HD Terrain: Nordland | Heights every 2.5 to 5 m, 3,678 real buildings. No aerial photographs | 101 MB |

In the game, open **Settings > Packs** and choose a pack. Its page compares the same place without and with it. Press **Download** there. It goes on in the background, can be cancelled, and goes on where it stopped.
Nothing is downloaded without that click. Packs are hosted on the [`packs-1`](https://github.com/atharvajshinde/Sortie/releases/tag/packs-1) release.

If you have a file already, drop it on the game window. It is checked and copied to its place. These work too:

```sh
sortie --install-pack hd-terrain-sierra.sortiepack
```

or putting it in the folder that **Settings > Packs** opens. Packs are switched on and off there. A damaged or unfinished file is refused with
the reason. While a map's pack is missing, the main menu says so in one line on Medium and High; `Del` on that line removes it for good.
The scripts that make the packs from public data are in `scripts/hd/`.

## First flight

**First flight** starts in the air and teaches turning, climbing and pulling G. **Training sortie** adds the take-off and
the landing:

1. Choose **Fly**, then **Training sortie**. You start on runway 34.
2. Hold `Shift` for full throttle. Above 75% the afterburner lights.
3. At 150 knots pull back with `S`. When you are climbing, press `G` to raise the gear.
4. Follow the yellow diamond north to the gate, then come back. When it is out of view, a yellow arrow shows which way to
   turn.
5. Press `G` to lower the gear, touch down below 160 knots and hold `K` to brake.

**Cold start** begins on the apron with everything off. A card names the next step and a ring marks its switch:

1. Battery on.
2. Starter on. Wait for 20% rpm.
3. Fuel on. Wait for idle.
4. Generator on. The screens test themselves and come up.
5. Exterior lights on, canopy shut, taxi light on. The ground crew pulls the chocks.
6. Release the parking brake. The marshaller shows you out: come ahead, turn, slow down or stop. Follow the blue line to the
   runway below 15 m/s, and slower in turns.

After a landing taxi back to your stand. The marshaller waits there and stops you on the mark.

`I` does all of it but the brake. Fuel too early gives a hung start: cut it and crank again. The steps follow real jets,
but most of the times are estimates ([sources](docs/reference-notes/cold-start.md)). For free flight choose
**Start parked and cold**.

**Watch the flight** in the pause menu and after a mission shows it again from any camera, faster, slower or stopped.

Press `H` in flight for key hints. In free flight `R` starts again in the air and `T` on the runway;
in a mission both start it again.

**Power**, **Fuel**, **Finding the way**, **Radar**, **Jammer and dispenser** and **Emergencies** teach the cockpit, one subject each and in any jet.

The other training flights cover the cannon, missiles, defence and bombs. The fights run from a pair of bandits to an
ace, a convoy, a depot at dawn and two damaged jets to bring home. Three more are flown over Nordland: up a fjord below
the ridges, from the runway against raiders over the sea, and among the Lofoten peaks. **Campaign** flies the other ten in
order with five jets: a lost one is not replaced. Nobody has yet tried by hand how hard they are.

## Play online

Choose **Online** in the main menu.

- **Host a game** sets the map, time of day, rules and number of computer pilots. You fly in it yourself.
- Games on your own network appear in the list. For any other, choose to join by address.
- Over the internet the host's router must let UDP port 47600 through to the host's computer.
- Pick your jet and what it carries on the same page.
- **Players begin** in the air, or on the runway with the engine running. Each side has its own end of the runway.
  Computer pilots always begin in the air.
- On the runway nobody can harm you until you roll or shoot, or 20 seconds have passed.
- Land, stop on the airfield and hold the brakes. After 12 seconds the jet has fuel, weapons and repairs again.
- Everybody needs the same version of Sortie.

A computer without a screen can host too. `sortie-server --help` lists the rules it takes:

```sh
cargo run --release -p sortie-net --bin sortie-server -- --start runway
```

## Controls

| Key | Action | Key | Action |
|---|---|---|---|
| `W` `S` | Nose down, nose up | `Space` or left click | Fire the cannon |
| `A` `D` | Roll left, right | `Enter` or right click | Launch a missile, or drop a bomb |
| `Q` `E` | Rudder, and steering on the ground | `X` | Drop a flare and chaff |
| `Shift` `Ctrl` | Throttle up, down | `Tab` | Next target |
| `G` `B` `K` | Gear, airbrake, wheel brakes | `N` `M` | Master arm, weapon mode |
| `I` | Start a cold jet by itself, or do the next step of the list | `Z` | Parking brake |
| `0` | Taxi light, landing light, off | `O` | Canopy, on the ground |
| `Alt` | Pointer for the switches, while held or after a tap | `C` or middle mouse | Look round in the cockpit |
| `1` `2` `3` `4` | Cockpit, chase, flyby, padlock | `C` + mouse | Look around |
| Mouse | Fly to the white circle | Left / right click | Fire cannon / launch missile or drop bomb |
| `L` | Auto look on, off | `Esc` | Pause |
| `U` | Online: scores, while held | `Y` | Online: write to the others |
| `Backspace` | Eject, held for half a second | `9` | Autopilot: hold height and heading |

**Every switch in the cockpit can be clicked.** Left click moves it on, right click back, and the wheel turns knobs. Click a
red cover first to open it. A label names the switch. The buttons beside each screen choose its page. All of it works online too.

**How much of it is yours** is up to **Settings > Pilot > Cockpit**. *Assisted* is the default: every switch that you do not touch is
set for you. In *Full* nobody helps. When something is wrong a card shows the list for it, and `I` does its next step.
**Random failures** breaks things without a reason; it is off unless you turn it on, and never works online.

You sit in the cockpit with a body of your own. In a fight the pilot's head turns to the threat; **Settings > Pilot**
sets what it turns to and how fast. Tap `C` to keep looking around with the mouse, and tap again to stop.

The jet flies to the circle you move with the mouse. While you look around, the keys fly it. **Settings > Pilot** has
the speed, a virtual stick instead of the circle, and a switch to turn mouse steering off.

**Settings > Pilot > Last seconds** turns the scene before a crash off.

Padlock keeps the camera on your target. `F2` shows every key and lets you change it.

<details>
<summary><b>Play your own music</b></summary>

Sortie ships no music, but it plays yours. Drop WAV or MP3 files on the game window, or put them in this folder, then press `F4`:

- Linux: `~/.config/sortie/music`, or under `$XDG_CONFIG_HOME`
- Windows: `%APPDATA%\sortie\music`

In flight, `P` plays or pauses, and `,` and `.` change track. The player has volume, speed (50 to 150%), shuffle and
repeat. Music gets quieter while a warning or missile tone sounds. A track can be up to 20 minutes long and uses about
10 MB of memory per minute.

The songs the game was made with can be opened from **Settings > Sound > Music**. They are other people's work, so Sortie neither ships nor
downloads them:

- Mission 21: [ON THE FLOOR X HARDTEKK (Ultra Slowed)](https://www.youtube.com/watch?v=-WfYA7kxZZc), floorage
- The opening: [Macarena (Slowed + Reverb)](https://www.youtube.com/watch?v=OToBXEuYvmo), LegoGuy Productions

</details>

## Proof

### Do they fly like the real jets?

An automated test flies each simulated jet at combat weight and compares it with a target. Results from 24 December 2026,
at sea level unless noted. The target is in brackets:

| | F-16C | F-15C | F/A-18C | F-22A | F-35A |
|---|---|---|---|---|---|
| Top speed | 404 m/s, Mach 1.19 (408) | 405 m/s, Mach 1.19 (408) | 365 m/s, Mach 1.07 (367*) | 400 m/s, Mach 1.18 (405*) | 366 m/s, Mach 1.08 (360) |
| Top speed at 12 km | 580 m/s, Mach 1.97 (590) | 737 m/s, Mach 2.50 (737) | 531 m/s, Mach 1.80 (531) | 597 m/s, Mach 2.02 (590) | 479 m/s, Mach 1.62 (472) |
| Climb rate | 266 m/s (255) | 254 m/s (254) | 224 m/s (228) | 304 m/s (315*) | 203 m/s (203*) |
| Stall speed | 59.9 m/s (62.2) | 57.5 m/s (59.4*) | 65.4 m/s (67.6*) | 59.4 m/s (59.0*) | 68.4 m/s (69.0*) |
| Take-off roll | 457 m (520) | 287 m (275) | 384 m (430*) | 306 m (330*) | 453 m (480*) |
| Sustained turn at Mach 0.85 | 17.6 degrees/s | 17.5 degrees/s | 14.5 degrees/s | 17.5 degrees/s | 14.3 degrees/s |

- Targets with a * are estimates, come from our own lift curve or, for the climb of the F-22A and F-35A, are often printed but not
  official. The others are published figures.
- The test allows 5% on speed, climb and stall, and 15% on the take-off roll.
- Sources are in [`hero-aircraft.md`](docs/reference-notes/hero-aircraft.md), and for the F-22A and F-35A in `data/aircraft/<jet>/aircraft.ron`.

### What is estimated

The switches are named and placed as in public pictures and documents, and what they do follows openly published sources, listed in
[`cockpit-systems.md`](docs/reference-notes/cockpit-systems.md). Nobody publishes how these jets work inside in detail. So pressures, flows, temperatures,
times, ranges of the radar and the places of most parts are estimates, marked as such in `data/aircraft/<jet>/systems.ron`. The game does not claim to be
accurate enough to learn a real aircraft from.

### Online play on a bad connection

Ten simulated players and 22 computer pilots fought for ten minutes with 40 ms of delay each way and 2% of the traffic
lost, on a simulated network:

| Measure | Result |
|---|---|
| Error in where you see another jet within 10 km, 99% of the time | under 0.07 m |
| Updates that had to correct your own jet | 0.5% |
| Traffic for each player | 251 kbit/s down, 56 kbit/s up |

### Frame cost

Time to make one whole frame at 1280 x 720, processor and graphics chip together. 60 fps allows 16.7 ms.

| View | Quality | Intel Iris Xe | No graphics chip (Mesa llvmpipe) |
|---|---|---|---|
| Chase scene | Potato | 3.6 ms | 25.8 ms |
| 16 jets in formation | Potato | 4.3 ms | 23.3 ms |
| Cockpit on the runway | Potato | 6.1 ms | 37.4 ms |
| Chase scene | High | 5.9 ms | 125 ms |
| 16 jets in formation | High | 7.1 ms | 208 ms |
| Cockpit on the runway | High | 8.8 ms | 303 ms |

Averages, measured on 22 December 2026 on a Core i5-1235U. Work since then made the slowest views faster: on High at
1280 x 720, flying above an overcast went from 16.6 to 11.0 ms and low, fast flight from 10.4 to 8.5 ms (23 December). Without a
graphics chip the game does not reach 60 fps yet.

On the airbase with its crew, on the same Intel Iris Xe on 24 December 2026:

| View | Potato | Medium | High |
|---|---|---|---|
| F-16C cockpit on the stand | 4.1 ms | 5.6 ms | 7.4 ms |
| F-15C during a cold start | 4.0 ms | 6.2 ms | 7.2 ms |
| Along the flight line | 3.7 ms | 5.6 ms | 7.6 ms |
| Into the open hangar | 3.0 ms | 3.7 ms | 6.3 ms |
| F-22A cockpit on the runway | 4.5 ms | 5.3 ms | 7.2 ms |
| F-35A cockpit on the runway | 4.4 ms | 5.1 ms | 7.0 ms |
| F-22A from behind | 3.2 ms | 3.4 ms | 6.2 ms |
| F-35A from behind | 3.3 ms | 5.0 ms | 6.0 ms |

> **Not measured yet:** Raspberry Pi, Steam Deck and older Intel graphics, and online play between two real computers.
> Every measurement so far is in [`docs/perf-log.md`](docs/perf-log.md).

## Development

Tasks run with [`just`](https://github.com/casey/just). Linting also needs
[`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny). Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before sending
changes.

| Command | What it does |
|---|---|
| `just build` | Release build of every crate |
| `just test` | Runs the test suite |
| `just lint` | Formatting, `clippy` with warnings as errors, and dependency rules |
| `just shots` | Reference screenshots without a display or graphics chip, into `target/shots/` |
| `just bench` | Frame-cost benchmark |
| `python3 scripts/readme_media.py` | Takes the pictures on this page again, after `just build` |

<details>
<summary><b>Where everything is</b></summary>

| Path | Contents |
|------|----------|
| `crates/sortie-core` | Shared basics: logging, frame statistics, random numbers |
| `crates/sortie-sim` | Flight model, weapons, damage, sensors and AI, with no graphics |
| `crates/sortie-gl` | The only crate that calls OpenGL |
| `crates/sortie-render` | Renderer, HUD, cockpit displays and menus |
| `crates/sortie-terrain` | Terrain generation, baking and level of detail |
| `crates/sortie-assets` | Aircraft model loading |
| `crates/sortie-input` | Devices, bindings and calibration |
| `crates/sortie-audio` | Synthesised sound and the music player |
| `crates/sortie-script` | Lua missions |
| `crates/sortie-net` | Online play and the server without a window |
| `crates/sortie-fetch` | Resumable HTTPS downloads with byte ranges, progress and cancel |
| `crates/sortie-update` | Delta manifests, resumable staging and crash-safe swap/rollback |
| `crates/sortie-setup` | Sortie setup window, uninstaller, release packer and swap helper |
| `crates/sortie-tools` | Baking, validation, screenshots and golden images |
| `crates/sortie-app` | The game binary |
| `data/` | Shaders, aircraft, terrain, fonts and missions |
| `packaging/` | Setup program, delta release files, archives, `.deb`, AppImage, Flatpak and Arch package |
| `docs/` | Decisions, art bible, performance log, reference notes |

</details>

| Read | For |
|---|---|
| [`PLAN.md`](PLAN.md) | Architecture, milestones and what counts as done |
| [`DESIGN.md`](DESIGN.md) | The rules behind the menus |
| [`docs/art-bible.md`](docs/art-bible.md) | How the world should look |
| [`docs/decisions.md`](docs/decisions.md) | Why things are the way they are |

## Credits

The Sierra uses public-domain data from the US Geological Survey. Nordland uses heights by Kartverket, colours from EOxCloudless
(modified Copernicus Sentinel data 2016) and land cover from ESA WorldCover, all CC BY 4.0 and changed for the game. The terrain packs add
USA Structures and N50 buildings, both CC BY 4.0. The five airframes are based on CC0 models by `mgg8`, and
the lettering is [B612](https://github.com/polarsys/b612), a typeface made for cockpit displays. Every asset, author and
licence is in [`assets/CREDITS.md`](assets/CREDITS.md).

Sortie was inspired by Linux Air Combat but is a separate project. It shares no code, assets, file formats or network
protocol with it. See [`NOTICE`](NOTICE).

## Licence

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or the [MIT licence](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Sortie by you, as
defined in the Apache-2.0 licence, shall be dual licensed as above, without any additional terms or conditions.
