# Interface design

The rules for every menu, card and in-flight strip. They apply to Sortie only.

## Idea: chart and kneeboard

A pilot plans on a printed chart and flies with cards strapped to one knee. The menus are those cards. The jet
stands on a drawing sheet, with its real dimensions.

## Rules

| Subject | Rule |
|---------|------|
| Cards | Flat paper with a 1 px ink border. No shadow, gradient, blur, glow or rounded corner. |
| Selected row | The whole row turns to ink with paper text. |
| Magenta | Only the one main action of a page, the route on a chart, and the edge of a finished objective. |
| Caution red | Only a loss or something the player must do. |
| Lettering | B612, made for cockpit displays. Regular for text, Bold for titles. Mono only in the HUD and frame rate. |
| Size | Everything is a multiple of 4 px at 1280 x 720 and grows with the window. |
| Contrast | At least 4.5:1 for all text, in day and night cards. A test checks it. |
| Day and night | The same layout with paper and ink exchanged. |
| Movement | Only the jet moves. Pages change at once. |
| Pictures | Only where they show what a choice changes, such as a pack. Both sides from the same place, each with its label. |
| Words | Sentence case, plain verbs, units on every number. No slogans. |

## Pages

- Three card shapes: a narrow column on the left, a wide form on the left, and a small card in the middle for
  Pause and Debrief.
- The path line at the top names the pages above. Esc, or a click on the path, goes back one level.
- Each page remembers its cursor.
- One sentence at the bottom explains the selected row, and the line under it lists the keys that work now.
- A list that does not fit is split into pages. It never shrinks or runs off the card.
- Every page works with the keyboard alone, the mouse alone and a gamepad alone.
- A value is read from the aircraft, map or mission file. If it is not known, the row is left out.

## Where it is

| File | Holds |
|------|-------|
| `crates/sortie-render/src/ui.rs` | Colours, sizes, layout and drawing |
| `crates/sortie-render/src/ui_overlay.rs` | What a page can contain |
| `crates/sortie-app/src/menu/pages.rs` | Every page and its text |
| `crates/sortie-app/src/hangar.rs` | The jet on its sheet |
