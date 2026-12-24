#!/usr/bin/env python3
"""Downloads the MakeHuman files (CC0) for the pilot's hands and the base's people, and checks their SHA-256.

Every file comes from one pinned commit. The files say themselves that they are CC0. MakeHuman has no skin
pictures there; `people.py` paints the skin.

Usage:
  python3 tools/blender/fetch_assets.py
"""

from __future__ import annotations

import hashlib
import os
import sys
import urllib.request
from pathlib import Path

MAKEHUMAN = (
    "https://raw.githubusercontent.com/makehumancommunity/makehuman/"
    "a8bc2d54ff0ac92e78ff71431b1023eda42bf482/makehuman/data/"
)

ASSETS = [
    (
        "assets/raw/makehuman/base.obj",
        MAKEHUMAN + "3dobjs/base.obj",
        "8e761e6624b8f54536409135d1636da63b32486a90d4897f84e121d144f6fb4c",
        "MakeHuman base mesh (CC0 1.0), for the pilot's hands and the people",
    ),
    (
        "assets/raw/makehuman/default.mhskel",
        MAKEHUMAN + "rigs/default.mhskel",
        "99f179bce0aa850b45d4191a1d0d234c5851f881c057439470ded3bddf729a24",
        "MakeHuman skeleton (CC0 1.0)",
    ),
    (
        "assets/raw/makehuman/default_weights.mhw",
        MAKEHUMAN + "rigs/default_weights.mhw",
        "0f3641d651ae3d00ad6b4ccee43142edb109d3bd909d27d9e4139ef1beed8625",
        "MakeHuman joint weights (CC0 1.0)",
    ),
]

# Shapes for the people: build, age, origin, height, then features of the face.
TARGETS = [
    ("macrodetails/african-female-young", "92d61eeb3c164b421fd5a7c3537ee45e7e1a51de4d49bf312e19c3df2be1d8fc"),
    ("macrodetails/african-female-old", "c165e7caf01aaf45511ebc78a441c8c73ead13231af1a8c6666941345f088b61"),
    ("macrodetails/african-male-young", "894abc1fbb3d28543a51fef16f89d5d4bdf9aa2e1534413339811a3d47818b7d"),
    ("macrodetails/african-male-old", "59ec94956b3525dbb30238d1239b2bce52adc3bfae091f12cd85d2570aa1933c"),
    ("macrodetails/asian-female-young", "095fe79694fa19e1fe98d93009ec116199bd524e081c640351a10eccf2cca1eb"),
    ("macrodetails/asian-female-old", "1a90cb281df640df55fbce3acd6588f27b28affeb96a7f693f6f038aefc204d8"),
    ("macrodetails/asian-male-young", "ed2e8c191cb6b87b4a2d97c80486acb2604fa549316c7aa2a738a5d5a14334dc"),
    ("macrodetails/asian-male-old", "36dc5a3a135ded33885e814806b0e3668ca5bf44bddcebdee48ae75ae68bc3d3"),
    ("macrodetails/caucasian-female-young", "118379f6e8ba9266247fdb8788a20e1df40a239f97ced0b9905bcbcc74f6e820"),
    ("macrodetails/caucasian-female-old", "6560982486c4b1a7a0b1d82b0ad3f09770c16b4f87c8f949537dc9cfc941a0b0"),
    ("macrodetails/caucasian-male-young", "70e228ba7164737dae664454394536fc5935fa48d333c1a97d77e2dc6eacc5f5"),
    ("macrodetails/caucasian-male-old", "b0d2b1d58cba0358af59833740e70229265f7da1c20a11240f4123b7192cfd6d"),
    ("macrodetails/universal-female-young-averagemuscle-maxweight", "3648e7f9b34d947726161b563b90ba92b29860bac4c4f82aea3cec37bad2bb4e"),
    ("macrodetails/universal-female-young-averagemuscle-minweight", "e53a4afc87ac2703460a59e8290b1111478aeee5c02ece6735328c1f8c62eb63"),
    ("macrodetails/universal-female-young-maxmuscle-averageweight", "2e56b09b44a8497b927585447fdaac5ea7293521d1f3a3df1059495873c53f4e"),
    ("macrodetails/universal-female-young-maxmuscle-maxweight", "1b4600abf475b517db2379338a4d36a5f77fb1ad94fd0b210451bfeaa9e7e9b6"),
    ("macrodetails/height/female-young-averagemuscle-averageweight-minheight", "375857dff927f67da53786fc5ac0545c473f4959e3b326727b6b91f49ebdd2e3"),
    ("macrodetails/height/female-young-averagemuscle-averageweight-maxheight", "3baacc70187410ebba2b62c56a53775266ab859b7844d47e658d36ee78493621"),
    ("macrodetails/universal-male-young-averagemuscle-maxweight", "3e77ff5a07a9b870db5226507e1cf8a295f0e09c109fb72142770f5f50427b5e"),
    ("macrodetails/universal-male-young-averagemuscle-minweight", "fac0d53b7051f4d1f06230d0b419e916eb5bae5ce67c031a9998fdde05229755"),
    ("macrodetails/universal-male-young-maxmuscle-averageweight", "c171ff9cc95e96273beb3e3b1969a01988c2d4982ebc6fe04bf81cf72ee3b295"),
    ("macrodetails/universal-male-young-maxmuscle-maxweight", "95392741389537889a37dc67a7d8453c93b30f27131e3e622bee3f30d1d8738c"),
    ("macrodetails/height/male-young-averagemuscle-averageweight-minheight", "76a79d873dc0820ae336645903591f8e6a8adc69865210a6a66f49908caa810b"),
    ("macrodetails/height/male-young-averagemuscle-averageweight-maxheight", "3baacc70187410ebba2b62c56a53775266ab859b7844d47e658d36ee78493621"),
    ("head/head-oval", "a17cd3a600588a344babe520fbd4d4edcb096db3328051fe692dfb997a1a678d"),
    ("head/head-square", "001d0d135d964daf4ad99ba46a0f77c5bc2378f04e53c2b5a20242ab19cbf265"),
    ("head/head-round", "bd96b745b19432ac838f15438aa87e9002f597e59353861721e12e6da0f2c625"),
    ("head/head-rectangular", "bbfcbd4d6334df18515e73abb707b8a948adb74e0aba88a728c8e146dd5f4e4b"),
    ("head/head-triangular", "09f898db574e636a35b6d39f455e04bfa0bc0248c89d32ad3c959cdb65b8fd1f"),
    ("head/head-age-incr", "ff677345bd81e3f439bdf75496bbee620ca3c3f029955a546837afd283abf73a"),
    ("head/head-fat-incr", "075d18cdfea9e781ae0152132bfea97ea9b901ffdece8d5e6866cb1744f10056"),
    ("head/head-fat-decr", "00473b6069f9cf6c05a2f1fd0c0bae20bb4ec45e9552bb5695f1d1533f3cc119"),
    ("nose/nose-hump-incr", "87f167e76cc908e8f28fed8623cf55e737f59499e8338cfe78f5d635382a5191"),
    ("nose/nose-scale-horiz-incr", "cc319e3ddb0523fa2b563dcfc840cf2f915a890abe5612009a0becebecd3c5ae"),
    ("nose/nose-scale-horiz-decr", "1227e6f513d202585e40045fe4234778597bb591ac492e7f9313347cd9a9f2ec"),
    ("nose/nose-scale-vert-incr", "b87163e4272d77bcdb7b51328504167f71a7a47b630dc9b13da9c68e0f06c20f"),
    ("nose/nose-point-up", "c8d556af4cc6fe5fbf340b1950156fffad3835524a191b47074466f244a92047"),
    ("nose/nose-curve-concave", "30dd70cfdf1ce1c77eabff12b49d238b05a3b36f95f2ba6f64d4b5b059292e58"),
    ("nose/nose-scale-depth-incr", "6bb03c3065e048d6e9abbcfa58961bfbe1753a307be0d3de477cac6aeaf5f750"),
    ("nose/nose-volume-decr", "97251aecca039f94ab6ea6f996eaf0b232aa4c44b39671a13ba0bc6c8f4bf6bb"),
    ("mouth/mouth-scale-horiz-incr", "ccfc39cca249883ebc46af6f2c96c4130df13a67ebce30a2550af17a48637770"),
    ("mouth/mouth-scale-horiz-decr", "07a9ef160755467a470bd0a1df035143d83ebddbc12e4612e69e93a64644405c"),
    ("mouth/mouth-upperlip-volume-incr", "b124cbd9b9be318264f61a143da603b42e0357ed92b4b6afd1b31a83daaf8568"),
    ("mouth/mouth-lowerlip-volume-incr", "dbdaf045b00c67bf8672d53bc8cf94eb3e3dea316de6fe18a278f7080564c65d"),
    ("mouth/mouth-angles-up", "8ddc2f53f4264742f4e10ddafd128e059e09c6a4268a2722e9495bad0f274898"),
    ("mouth/mouth-laugh-lines-in", "73ffbdf95dfbb2c6b6381d6a78621c9b97a8823c2129f99244bb7535edd055db"),
    ("chin/chin-width-incr", "deef506bfe1883d9d4c38667332c9970785226566efbae4724fd3d60c02efcf4"),
    ("chin/chin-width-decr", "ac081bd1652c203fc8973f20988a868a423a49f1fe6449cb974727fd46c26af1"),
    ("chin/chin-prominent-incr", "d2493ca5f69aabeb8557d77a56c49cfcf2062ff90c0cad03073d87990d11448b"),
    ("chin/chin-height-incr", "8b13d4a1e0f4b105cb51a346cd8a3618c9349e620d0197cc442905e83de8ae53"),
    ("chin/chin-cleft-incr", "93f523e952d436094321a5ec8ea38bafcdbe272ada894d3dfa12de7bd4c717d5"),
    ("chin/chin-jaw-drop-decr", "0174f6e636e7d5b136b09f5e1ebc6b6d68045adceef3e84fb813965e14660299"),
    ("eyebrows/eyebrows-trans-up", "b685788eecc7629bda0b68a414b2277afbd8636fd7605b3acbd0dabc5d46abda"),
    ("eyebrows/eyebrows-trans-down", "38f7de378d535d51f2e50dc2568121a8769445f9a62423bd0a5e688c47ea3225"),
    ("eyebrows/eyebrows-trans-forward", "b02d5416bf663e3b77d3ccb44348f735a3a046f5c7df7dd4160b88485a02e7bd"),
    ("forehead/forehead-temple-decr", "87e64d4445da6c36d19eb1543be6c1047184d2a830314e48d522a1789b921612"),
    ("neck/neck-scale-horiz-incr", "60be8afb75b4c6e41f0157a157cdeba09b6efb5597e417ccd155e14cb06a216d"),
    ("neck/neck-scale-horiz-decr", "9f63b4b73461064d2f5173eefe7f3929870025b040c2fe70a5508be493067c99"),
    ("cheek/l-cheek-bones-incr", "244ffa39d2d2db94ff15130719346b4cae2236bf2a309c5682eac352da06be50"),
    ("cheek/l-cheek-volume-incr", "edb0bf9389aa7fd00f9d735603729b687b3899e9a6df0934ca14aa4d44574e27"),
    ("cheek/l-cheek-volume-decr", "527d19395f33c02caf3b32254e78702156cdf63c17e4c0e3dd79cca004fa27be"),
    ("eyes/l-eye-bag-incr", "fd3fc50d640d510ffee64862bac239d81495e6f57eae1a5772375f4973ca04cb"),
    ("eyes/l-eye-height2-decr", "11f97a658461ab341b75165acc280dd5541a0ebf57d84dab24819a3af8ee5d25"),
    ("eyes/l-eye-scale-decr", "a66719f1a42badd955fb0c725ac453969d7fda05cc6e4f4770d388b076703dc7"),
    ("eyes/l-eye-scale-incr", "f35550dc3170ca1c0aacae0b598ca139e4f1f913f2ccea146ec6ea5b4e050dbb"),
    ("cheek/r-cheek-bones-incr", "a393f67acce21568ab832091daadab267685d464492647cb0c4e8cb5af58c4c9"),
    ("cheek/r-cheek-volume-incr", "dfdde51eb34b3e2c70a4c0c9fe876339dd80ee6ec0fbb3f798e630af556f9695"),
    ("cheek/r-cheek-volume-decr", "3a356f2f6434ccefa633981dff1b7866ce1feb8427918f35f81b6adffa4599b5"),
    ("eyes/r-eye-bag-incr", "60bdf910850f5cc89bccb2950b5f1a63fa5960e79ec42746cf5f486719e3662f"),
    ("eyes/r-eye-height2-decr", "8fbe66bf11786f68697b5ba720f6f76e1a99f0db066249d369e4476e016f3f64"),
    ("eyes/r-eye-scale-decr", "f43ba41146723a192c755330aa8baa77b638bc28f3736c448e5ce72e8a588f32"),
    ("eyes/r-eye-scale-incr", "e1f4cb48575b60a46589635b99a8b87587ba82d7524a8ac1445ace0ba002e918"),
]
ASSETS += [
    (f"assets/raw/makehuman/targets/{name}.target", MAKEHUMAN + f"targets/{name}.target", digest, "MakeHuman shape (CC0 1.0)")
    for name, digest in TARGETS
]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    root = Path(__file__).resolve().parents[2]
    for rel, url, expected_hash, desc in ASSETS:
        dest = root / rel
        if dest.exists() and sha256(dest) == expected_hash:
            print(f"[OK]  {rel} ({desc})")
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        print(f"[GET] {rel} <- {url}")
        req = urllib.request.Request(url, headers={"User-Agent": "Sortie-Asset-Fetch/1.0"})
        with urllib.request.urlopen(req, timeout=180) as r, dest.open("wb") as out:
            out.write(r.read())
        got = sha256(dest)
        if got != expected_hash:
            print(f"[ERR] SHA-256 mismatch for {rel}: expected {expected_hash}, got {got}", file=sys.stderr)
            return 1
        print(f"[OK]  Verified {rel} ({os.path.getsize(dest)/1024:.1f} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
