# Contributing to Sortie

Thanks for your interest in contributing. For larger changes or new features, please open an issue first so we can agree on the approach before you write code. See [`README.md`](README.md) for the crate layout and [`DESIGN.md`](DESIGN.md) for UI rules.

## Before opening a pull request

- `just lint` (`rustfmt`, `clippy -D warnings`, `cargo deny check`) and `just test` pass cleanly.
- **Rendering or UI changes:** Run `just shots` and `just golden`. If an intentional visual change updates the golden images, inspect the output carefully and attach before/after screenshots to your pull request.
- **Performance changes:** Include before-and-after `just bench` numbers in the pull request description.
- **New dependencies:** Explain why the crate is needed in the pull request description. `deny.toml` enforces our dependency policy; copyleft licenses and heavy game-engine frameworks are not accepted.

## Code standards

- Use SI units internally and include the unit in field names (for example, `wing_area_m2` or `speed_mps`).
- No `unwrap()` outside tests and startup, and no `todo!()` or stubs.
- `unsafe` code and raw OpenGL calls belong exclusively in `crates/sortie-gl`. Every `unsafe` block must document its safety invariant.
- The default render path must work on both **desktop OpenGL 3.3** and **OpenGL ES 3.0**.
- Aerodynamic and aircraft systems values in `data/aircraft/` must cite a public source in the data file, and any estimated values must be marked `estimated: true`.

## Clean-room originality

- Never copy or port code, data, assets, or text from Linux Air Combat or any other GPL-licensed project.
- All submitted art, audio, and data assets must be original work or permissively licensed (CC0 or CC-BY) and documented in [`assets/CREDITS.md`](assets/CREDITS.md).

## Licensing

Contributions are dual-licensed under the MIT License and Apache License 2.0, as described in [`README.md`](README.md#license).
