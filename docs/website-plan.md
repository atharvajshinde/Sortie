# Website plan

One page where a visitor sees the game, understands that it is free software, and downloads the Windows installer.

Status: 2026-12-23. Page built. Not deployed: GitHub Pages is not switched on yet (section 5).

## 1. What it must do

| Visitor | Needs | Where |
|---|---|---|
| A Windows player | The installer in one click, and what to expect from it | First screen, then "Install" |
| Someone who cares about free software | The licence in its own words | "Licence", the dark band |
| A Linux player | Commands that build the game, or the files once they are released | "Install" |
| A developer | The repository and how to help | Header, "Source", footer |

## 2. Rules

- The look is `DESIGN.md`: paper, ink, 1 px lines, B612. Magenta marks only the download.
- MIT comes first. The page also says that Apache-2.0 is the alternative, and that some assets have their own licences.
- Every number comes from the README or the release. What is not measured is said to be not measured.
- What gets in a player's way is said before the download: the installer is unsigned, and the game needs a song that
  it cannot include.
- Pictures are game screenshots from `docs/media`, so `scripts/readme_media.py` renews the page too.
- No framework, tracker, cookie or outside font.

## 3. Sections

1. Airshow picture with the download card: version, size, system, licence
2. Install: three steps on Windows, checksum, Linux
3. Licence: the grant from `LICENSE-MIT`, set large
4. Three jets with figures measured in the simulator
5. Potato against High, with a slider
6. What there is to play, over the cockpit picture
7. Source: clone command, issues, contributing, plan

## 4. New releases

The HTML names v0.1.0, so the download works without JavaScript. With it, the page asks GitHub for the latest release and
updates the link, version, size and checksum. It also lists Linux files as soon as a release has them. If GitHub does
not answer, the written link stays.

## 5. Going live

1. Merge this branch and push.
2. In the repository settings, open Pages and choose "GitHub Actions" as the source.
3. Run the "Website" workflow. The address will be https://atharvajshinde.github.io/Sortie/.
4. Put that address in the repository's "About" box, the README and `packaging/*.metainfo.xml`.

`just site` builds the same files into `target/site/` for a look on your own computer.
