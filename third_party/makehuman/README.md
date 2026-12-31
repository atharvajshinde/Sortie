# MakeHuman files (CC0 1.0)

Source files for `tools/blender/people.py`, kept here for computers that cannot download them. The game does not ship them.

- From https://github.com/makehumancommunity/makehuman, commit `a8bc2d54ff0ac92e78ff71431b1023eda42bf482`.
- Base mesh, skeleton, weights, eyes, modifiers and the adult shape targets. Child and genital targets are left out. The
  repository has no skin pictures. No program code is included; that part of MakeHuman is AGPL.
- Paths inside the archive are those of the repository. Unpack from the root of Sortie:

```bash
mkdir -p assets/raw/makehuman/full
tar -xJf third_party/makehuman/makehuman-cc0-adult.tar.xz -C assets/raw/makehuman/full
```
