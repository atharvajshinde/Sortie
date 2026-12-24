# The trailer

44 seconds, cut to its own music. Every picture is drawn by the game and every sound is synthesised, so nothing in it needs a licence.

**On Google Colab:** open [`sortie_trailer.ipynb`](https://colab.research.google.com/github/atharvajshinde/Sortie/blob/claude/cool-mccarthy-3c842s/tools/trailer/sortie_trailer.ipynb),
choose a T4 GPU and run all.

**On a Linux PC** with the game's build packages, ffmpeg and Python's numpy, scipy, pillow and opencv:

```sh
SIZE=1920x1080 FPS=60 bash tools/trailer/render.sh ~/trailer
```

| File | What it is |
|---|---|
| `shots/*.cine`, `*.args` | One shot each: flying, weapons, cameras, slow motion; and the game's options for it |
| `director.patch` | Teaches a copy of the game, at the commit in `base`, to read them (`CINE=file`). The game itself does not change |
| `music.py` | The soundtrack, 132 beats a minute |
| `compose.py` | The cut (`CUTS`), titles (`TITLES`), grade and end card. `--sheet 40` makes a contact sheet instead |
| `render.sh` | All of it in order. Finished shots are kept, so it can go on after a stop |
