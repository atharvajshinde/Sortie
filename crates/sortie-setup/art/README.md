# Picture of the setup window

`hero.png` is a part of `docs/media/f35a_dark.jpg`, a picture from the game:

```
convert docs/media/f35a_dark.jpg -crop 1317x1350+780+0 +repage -resize '800x820!' -strip -define png:color-type=2 crates/sortie-setup/art/hero.png
```

`src/render.rs` moves the flame and blinks the red light, so it knows where in the picture they are.
