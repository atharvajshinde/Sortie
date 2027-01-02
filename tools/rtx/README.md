# Linux RTX flight profile

Run `scripts/fly-rtx.sh` for the menu or `scripts/fly-rtx.sh --camera chase --sky golden_hour` to fly immediately. The script requests High, borderless fullscreen, a 1920×1080 window and a 144 FPS limit. Fullscreen follows the desktop resolution and refresh rate. The simulation still runs at 120 Hz. The script requests NVIDIA PRIME offload and uses X11 when available.

* **Mountain shadows** use a CUDA mesh of the map's elevation samples. OptiX traces four visibility rays per sample toward the sun. The existing sun map blends between bakes as the sun moves. These shadows cover terrain occlusion only. The helper exits when its terrain unloads. Use `SORTIE_RTX=0` to use the CPU sweep.
* **DLSS Super Resolution** uses the Quality ratio, 1280×720 into 1920×1080 on a 1080p display. Vulkan and desktop OpenGL share color, depth, motion and output images on the same GPU. The HUD and menus are drawn at output resolution. Cinema mode and Low bypass DLSS. Use `SORTIE_DLSS=0` for native resolution. Fine details in motion, transparent clouds and canopy effects can show ghosting.
* **Assisted handling** checks the next four seconds of the flight path for terrain and displays PULL UP with the gear up. It leaves the controls with the pilot. AI pilots now sample intervening terrain and adjust closure in tail pursuit.

## Controller

The default left stick controls pitch and roll with a circular dead zone. Use the right stick for rudder. Hold the left stick button to look around with the right stick, then click the right stick to center. The bumpers change throttle. LT brakes, RT or A fires the gun, B releases a weapon, Y cycles weapons and X dispenses countermeasures. D-pad right toggles master arm, up selects a target, down toggles gear and left toggles airbrakes.

Existing custom bindings stay in place. F2 opens the controls. Set `rumble_percent` in `~/.config/sortie/controls.ron` from 0 to 100 for wheel, G-load and buffet feedback. Pads without vibration support skip the effect.

## Rebuild on Linux x86-64

The normal Cargo build needs no NVIDIA SDK. The optional profile was tested with CUDA 13.5, a C++17 compiler, OpenGL and Vulkan development headers, and the following SDK checkouts. Keep the SDKs and NVIDIA runtime outside Git and review their licenses before use or distribution.

* [OptiX headers](https://github.com/NVIDIA/optix-dev/tree/f1f6dd803f3159992d248178f6e09421c6eb8b6d)
* [DLSS SDK](https://github.com/NVIDIA/DLSS/tree/9981c6350dc58c0ce21f024fd65e31e851c31689) including the Linux x86-64 release library
* [Vulkan headers](https://github.com/KhronosGroup/Vulkan-Headers/tree/b32b336a4e540ca06c830c48deee337b6f5bca20) if the system lacks them

From the repository root, use absolute SDK paths and the default Cargo target directory.

```sh
export OPTIX_INCLUDE=/path/to/optix-dev/include
export SORTIE_DLSS_SDK=/path/to/DLSS
# Only needed with a separate Vulkan headers checkout
export CPLUS_INCLUDE_PATH=/path/to/Vulkan-Headers/include
tools/rtx/build.sh
python3 tools/rtx/test.py
scripts/fly-rtx.sh --camera cockpit --combat-demo --frames 1500 --bench
```

Look for `OptiX traced mountain shadows` and `DLSS Super Resolution evaluated` in the log. A missing helper or failed GPU bake falls back to the CPU. An unavailable DLSS feature falls back to the configured resolution. Running Cargo again without `SORTIE_DLSS_SDK` builds the portable version.
