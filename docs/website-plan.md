# Website plan

One page where a visitor sees the game, understands that it is free software, and downloads the Windows installer.

Status: 2026-12-23. Live at https://atharvajshinde.github.io/Sortie/.

## 1. What it must do

| Visitor | Needs | Where |
|---|---|---|
| A Windows player | The installer in one click, and what to expect from it | First screen, then "Install" |
| Someone who cares about free software | The licence in its own words | "Licence", the dark band |
| A Linux player | Commands that build the game, or the files once they are released | "Install" |
| A developer | The repository and how to help | Header, "Source", footer |

## 2. Rules

- The game's own pictures carry the page, full width. The colours are those of its dusk: night, violet and apricot, with
  cream for the licence. Apricot marks the download. Lettering is Archivo (OFL), wide and heavy for titles. `DESIGN.md`
  is for the menus in the game and does not apply here.
- MIT comes first. The page also says that Apache-2.0 is the alternative, and that some assets have their own licences.
- Every number comes from the README or the release. What is not measured is said to be not measured.
- What gets in a player's way is said before the download: the installer is unsigned, and the game needs a song that
  it cannot include.
- Every picture is taken by the game. `scripts/readme_media.py web` renews the wide ones in `website/media`, and the
  comparison uses two from `docs/media`.
- The video has no sound, can be paused, and does not start for visitors who ask for less motion.
- No framework, tracker, cookie or outside font.

## 3. Sections

1. Airshow video with the download and the source
2. Licence: MIT cut out of the sky, and the grant from `LICENSE-MIT`
3. Five jets, one wide picture each, with figures measured in the simulator
4. Four of the liveries
5. The cockpit, and what there is to play
6. Potato against High, with a slider
7. Install: three steps on Windows, checksum, Linux
8. The airbase at dusk: download, source, issues, contributing, plan

## 4. New releases

The HTML names v0.2.0, so the download works without JavaScript. With it, the page asks GitHub for the latest release and
updates the link, version, size and checksum. It also lists Linux files as soon as a release has them. If GitHub does
not answer, the written link stays. Text marked `data-next` describes what v0.2.0 lacks and goes away with a later release.

## 5. Going live

1. Merge this branch and push.
2. In the repository settings, open Pages and choose "GitHub Actions" as the source.
3. Run the "Website" workflow. The address will be https://atharvajshinde.github.io/Sortie/.
4. Put that address in the repository's "About" box, the README and `packaging/*.metainfo.xml`.

`just site` builds the same files into `target/site/` for a look on your own computer.

## 6. The video

`website/media/airshow.mp4` is part of the opening airshow, 30 pictures a second, without its song. To make it again, start
the game without a sound device (`SDL_AUDIODRIVER=bogus`) with
`--size 1920x1080 --render-scale 1 --tier high --sky dusk --no-vsync --record <folder>`, touch no key until it is over, then
cut off the black bars and join the pictures with ffmpeg. The end fades into the start, so that it loops.
