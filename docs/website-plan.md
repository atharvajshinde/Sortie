# Website plan

One page where a visitor sees the game, understands what it is, and downloads it. Live at
https://atharvajshinde.github.io/Sortie/, second design of 2026-12-24.

## 1. The idea

**The page is the Hangar's drawing sheet.** The first screen shows all six jets from above on a 2 m grid, at one scale.
Choosing one fills the title block with its figures, offers its paints and changes the picture below. No other page can
use this, because it is made of this game's models and numbers.

`DESIGN.md` applies here as it does in the menus: the day and night cards, ink lines, square corners, B612, and magenta
for the one main action, the download. Dark mode is the night card, by the visitor's own setting.

## 2. Rules

- Headings name what follows. No slogans, no pairs of short sentences, no rows of feature boxes.
- A list is a real list: the missions and their texts come from `data/missions`.
- Every number comes from the README, the aircraft's data or the release. What is not measured is said to be not measured.
- What gets in a player's way is said openly: the installer is unsigned, and the game needs a song it cannot include.
- Nothing moves by itself. The video plays when asked.
- No framework, tracker, cookie or outside font. The page works without JavaScript, with the F-16C chosen.

## 3. Pictures

| Files | Made by |
|---|---|
| `website/media/plan/` | `tools/blender/plan_views.py`: each is 14.4 x 20.8 m of real size, so equal widths are to scale |
| Wide pictures | `scripts/readme_media.py web` |
| The comparison, the apron and the video's first picture | `docs/media`, copied by `scripts/build_site.sh` |
| `pack_town_*.webp` | `scripts/pack_pictures.py` with `SIZE` doubled, then saved as WebP |
| `airshow.mp4` | See section 5 |

## 4. New releases

The HTML names a release that works, so the download needs no JavaScript. With it, the page asks GitHub for the latest
release and updates the link, version, size and checksum. It also lists Linux files as soon as a release has them. If
GitHub does not answer, the written link stays. After a release, update version, size and checksum in the HTML too.

A push to `main` publishes the page through the "Website" workflow. `just site` builds it into `target/site/`.

## 5. The video

`website/media/airshow.mp4` is part of the opening airshow, 30 pictures a second, without its song. To make it again, start
the game without a sound device (`SDL_AUDIODRIVER=bogus`) with
`--size 1920x1080 --render-scale 1 --tier high --sky dusk --no-vsync --record <folder>`, touch no key until it is over, then
cut off the black bars and join the pictures with ffmpeg. The end fades into the start, so that it loops.
