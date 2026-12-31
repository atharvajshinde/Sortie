# Interface design

Visual and interaction rules for every menu, card, and in-flight overlay in Sortie.

## Theme: chart and kneeboard

A pilot plans on a printed chart and flies with reference cards strapped to a kneeboard. Sortie's menus follow that metaphor: flat paper cards, crisp ink lines, and the hangar displaying each of the six jets (F-16C, F-15C, F/A-18C, F-22A, F-35A, and XF-15 Altair) on a scaled drawing sheet with real dimensions.

## Rules

| Area | Rule |
|---|---|
| Cards | Flat paper fill with a 1 px ink border. No drop shadows, gradients, blur, glow, or rounded corners. |
| Selected row | Full-width inverted highlight: ink fill with paper text. |
| Magenta | Reserved strictly for the single primary action on a page, the route line on a chart, and the border of a completed objective. |
| Caution red | Reserved strictly for losses, warnings, or actions the player must address. |
| Typography | B612 throughout (designed for cockpit displays). Regular for body text, Bold for headings, Mono only in the HUD and frame-rate readout. |
| Grid & scaling | Every dimension is a multiple of 4 px at 1280 × 720 and scales proportionally with window size. |
| Contrast | Minimum 4.5:1 contrast for all text in both day and night themes, enforced by an automated test. |
| Day & night | Identical layout with paper and ink roles swapped. |
| Motion | Only the 3D aircraft moves. Page transitions are instant. |
| Preview images | Shown only where they illustrate a concrete choice (such as an HD terrain pack), using matching camera viewpoints with clear labels on each side. |
| Copy | Sentence case, plain verbs, explicit units on every number, no marketing slogans. |

## Page structure

- Three card geometries: a narrow left column, a wide left form, and a centered modal card for Pause and Debrief.
- A breadcrumb line at the top shows the current path. Pressing `Esc` or clicking an ancestor steps back one level.
- Every page remembers its cursor position.
- A single-sentence description at the bottom explains the highlighted row, with a key-hint strip directly underneath showing currently active bindings.
- Long lists paginate cleanly rather than shrinking text or overflowing the card.
- Every screen is fully operable with keyboard alone, mouse alone, or gamepad alone.
- Displayed aircraft, map, and mission specs are read directly from their `.ron` data files; unknown fields are omitted rather than guessed.

## Implementation

| Path | Responsibility |
|---|---|
| `crates/sortie-render/src/ui.rs` and `crates/sortie-render/src/ui/` | Palette, sizing, layout engine, and card/widget rendering |
| `crates/sortie-render/src/ui_overlay.rs` | Page data model and widget definitions |
| `crates/sortie-app/src/menu/` | Menu state, navigation, and page definitions |
| `crates/sortie-app/src/hangar.rs` | Aircraft drawing sheet and hangar camera |
