# Contributing to Sortie

[`PLAN.md`](PLAN.md) is the source of truth for architecture, milestones and
acceptance criteria. Work is done one milestone at a time, so please open an
issue before starting anything large.

## Before you open a pull request

- `just lint` and `just test` pass.
- Rendering changes: run `just shots`, look at the images, and attach them to
  the pull request.
- Performance changes: include measurements, and record milestone results in
  `docs/perf-log.md`.
- New dependencies are justified in `docs/decisions.md`. Copyleft licences and
  heavy engine frameworks are not accepted.

## Code

- SI units internally; name the unit in the field (`wing_area_m2`).
- No `unwrap()` outside tests and startup, no `todo!()` or stubs.
- `unsafe` and OpenGL calls live only in `sortie-gl`, and each `unsafe` block
  documents its invariant.
- The default render path must run on desktop GL 3.1 and GLES 3.0.
- Aerodynamic and performance numbers cite a public source in the data file, and
  estimates are marked `estimated = true`.

## Originality

- Never copy or port code, data, assets or text from Linux Air Combat or any
  other GPL project. Reading them for ideas is fine; write notes in your own
  words in `docs/reference-notes/`.
- Assets must be your own work or CC0 / CC-BY, and listed in
  `assets/CREDITS.md`.

## Licensing of contributions

Contributions are dual licensed under MIT and Apache-2.0, as described in the
[README](README.md#licence).
