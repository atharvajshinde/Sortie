"""Cuts the recorded shots to the beat, grades them and sets the titles.

compose.py SHOTS_DIR MUSIC.wav OUT.mp4 [--size 1920x1080] [--fps 60] [--fonts DIR] [--logo PNG] [--sheet N]
"""
import argparse, glob, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFont

BEAT = 60 / 132.0
PINK, PAPER = (226, 118, 164), (236, 240, 233)
# From this beat: the shot, seconds to skip in it, and its playing speed.
CUTS = [
    (0, '01_ramp', 0, 1), (6, '02_cockpit', .3, 1), (10, '03_takeoff', 0, 1),
    (14, '04_pass', .02, 1), (18, '05_f16', .1, 1), (22, '06_f15', .1, 1), (26, '07_fa18', .1, 1),
    (30, '08_f22', .1, 1), (34, '09_f35', .1, 1), (38, '10_cone', .2, 1), (42, '11_launch', 0, 1),
    (50, '12_kill', None, 1), (56, '13_gun', None, 1), (59, '15_flares', .1, 1), (62.5, '14_bomb', None, 1),
    (66.5, '16_storm', None, 1), (70.5, '17_xf15', .1, 1), (74.5, '18_five', .2, 1), (81, '19_fan', 0, 1),
]
# Seconds into a shot at which something goes off, and the beat it belongs on.
ON_BEAT = {'12_kill': (1.0, 52), '13_gun': (.6, 57), '14_bomb': (1.067, 63.5), '16_storm': (.567, 67.5)}
END, BLACK = 98, 92.6
HITS = {0: .5, 6: .5, 10: .6, 16: 1.6, 18: .8, 22: .8, 26: .8, 30: .8, 34: .8, 38: 1, 42: .4, 52: 1.8, 56: .5, 57: .45,
        59: .8, 62.5: .5, 63.5: 1.3, 66.5: .5, 67.5: 1.2, 70.5: .9, 74.5: 1, 81: .9, 88: 1}
# From beat, to beat, words, and which kind of title.
TITLES = [
    (1, 5.6, 'FREE.', 'big'), (6.5, 9.7, 'OPEN SOURCE.', 'big'), (10.5, 13.7, 'BUILT FROM SCRATCH.', 'big'),
    (18.2, 21.8, 'F-16C', 'jet'), (22.2, 25.8, 'F-15C', 'jet'), (26.2, 29.8, 'F/A-18C', 'jet'),
    (30.2, 33.8, 'F-22A', 'jet'), (34.2, 37.8, 'F-35A', 'jet'), (38.2, 41.8, 'MACH 1', 'jet'),
    (56.2, 58.8, 'GUNS.', 'word'), (59.2, 62.3, 'FLARES.', 'word'), (62.7, 66.3, 'BOMBS.', 'word'),
    (66.7, 70.3, 'STORMS.', 'word'), (70.7, 74.3, 'AND ONE THAT NEVER EXISTED.', 'word'),
    (74.7, 77.6, '18 MISSIONS.', 'word'), (77.8, 80.8, 'ONLINE DOGFIGHTS.', 'word'),
]


def ease(x): x = np.clip(x, 0, 1); return 1 - (1 - x) ** 3
def smooth(x): x = np.clip(x, 0, 1); return x * x * (3 - 2 * x)


class Film:
    def __init__(self, a):
        self.a, self.fps = a, a.fps
        self.W, self.H = a.size
        self.h = int(round(self.W / 2.4 / 2)) * 2
        self.files = {}
        for _, n, _, _ in CUTS:
            self.files[n] = sorted(glob.glob(f'{a.shots}/{n}/*.jpg') or glob.glob(f'{a.shots}/{n}/*.png'))
            if not self.files[n]: sys.exit(f'no pictures of {n}')
        self.s = self.W / 1920
        y, x = np.mgrid[0:self.h, 0:self.W].astype(np.float32)
        r2 = ((x / self.W - .5) * 2) ** 2 + ((y / self.h - .5) * 2) ** 2
        self.vig = (1 - .20 * np.clip(r2 - .35, 0, 2) ** 1.2)[..., None].astype(np.float32)
        rng = np.random.default_rng(1)
        self.grain = [cv2.GaussianBlur(rng.normal(0, 1, (self.h, self.W)).astype(np.float32), (0, 0), .7)[..., None] * .011 for _ in range(6)]
        self.fonts = {}
        logo = Image.open(a.logo).convert('RGBA')
        self.logo = np.asarray(logo.resize((int(760 * self.s), int(760 * self.s * logo.height / logo.width)), Image.LANCZOS), np.float32) / 255

    def font(self, px, bold=True):
        k = (int(px * self.s), bold)
        if k not in self.fonts:
            self.fonts[k] = ImageFont.truetype(f'{self.a.fonts}/B612-{"Bold" if bold else "Regular"}.ttf', k[0])
        return self.fonts[k]

    def read(self, name, i):
        f = self.files[name]; im = cv2.imread(f[max(0, min(i, len(f) - 1))], cv2.IMREAD_COLOR)[..., ::-1]
        if im.shape[1] != self.W or im.shape[0] != self.h:
            # Previews are rendered small and 16:9; the real ones already fit.
            hh = int(im.shape[1] / self.W * self.h); top = max(0, (im.shape[0] - hh) // 2)
            im = cv2.resize(im[top:top + hh], (self.W, self.h), interpolation=cv2.INTER_CUBIC)
        return im.astype(np.float32) / 255

    def words(self, layer, text, font, xy, spacing, fill, alpha):
        d = ImageDraw.Draw(layer); x, y = xy
        for ch in text:
            d.text((x, y), ch, font=font, fill=fill + (int(255 * alpha),)); x += d.textlength(ch, font=font) + spacing
        return x

    def width(self, text, font, spacing):
        return sum(font.getlength(c) + spacing for c in text) - spacing

    def titles(self, im, b):
        layer = Image.new('RGBA', (self.W, self.h)); s = self.s; used = False
        for a, z, text, kind in TITLES:
            if not a <= b < z: continue
            used = True; i = (b - a) * BEAT; o = (z - b) * BEAT
            on, off = ease(i / .28), smooth(o / .16); al = float(min(on, off))
            if kind == 'big':
                f = self.font(84); sp = (10 + 5 * i) * s
                x = (self.W - self.width(text, f, sp)) / 2
                self.words(layer, text, f, (x, self.h * .80 - 46 * s), sp, PAPER, al)
            else:
                size = 118 if kind == 'jet' else (64 if len(text) > 20 else 84)
                f = self.font(size); x = 110 * s - (1 - on) * 70 * s; y = self.h - (190 if kind == 'jet' else 165) * s
                d = ImageDraw.Draw(layer)
                d.rectangle([x - 34 * s, y + 12 * s, x - 24 * s, y + 12 * s + size * 1.08 * s * on], fill=PINK + (int(255 * al),))
                # Letters lock in one after the other.
                n = int(np.ceil(i / .018)); pool = '0123456789/-#'
                shown = ''.join(c if k < n - 4 or c in ' .' else (pool[(k * 7 + int(i * 60)) % len(pool)] if k < n else ' ') for k, c in enumerate(text))
                self.words(layer, shown, f, (x, y), 2 * s, PAPER, al)
        if not used: return im
        t = np.asarray(layer, np.float32) / 255
        shade = cv2.GaussianBlur(t[..., 3], (0, 0), 14 * s)[..., None] * .55
        glow = cv2.GaussianBlur(t[..., :3] * t[..., 3:], (0, 0), 9 * s) * .22
        return im * (1 - shade) * (1 - t[..., 3:]) + t[..., :3] * t[..., 3:] + glow

    def put_logo(self, im, k, scale, y):
        L = self.logo; h, w = L.shape[:2]; h2, w2 = int(h * scale), int(w * scale)
        L = cv2.resize(L, (w2, h2), interpolation=cv2.INTER_AREA if scale < 1 else cv2.INTER_CUBIC)
        full = np.zeros((self.h, self.W, 4), np.float32); x0, y0 = (self.W - w2) // 2, int(y - h2 / 2)
        ys, xs = max(0, y0), max(0, x0); ye, xe = min(self.h, y0 + h2), min(self.W, x0 + w2)
        full[ys:ye, xs:xe] = L[ys - y0:ye - y0, xs - x0:xe - x0]
        al = full[..., 3:] * k
        shade = cv2.GaussianBlur(al[..., 0], (0, 0), 22 * self.s)[..., None] * .6
        glow = cv2.GaussianBlur(full[..., :3] * al, (0, 0), 16 * self.s) * .5
        return im * (1 - shade) * (1 - al) + full[..., :3] * al + glow

    def frame(self, n):
        t = n / self.fps; b = t / BEAT; s = self.s
        cut = max((c for c in CUTS if c[0] <= b + 1e-6), key=lambda c: c[0])
        start, name, skip, speed = cut
        if skip is None: skip = ON_BEAT[name][0] - (ON_BEAT[name][1] - start) * BEAT
        im = self.read(name, int(round((skip + (t - start * BEAT) * speed) * self.a.src_fps)))
        hit = 0.0
        for k, v in HITS.items():
            age = (b - k) * BEAT
            if 0 <= age < 1: hit = max(hit, v * np.exp(-age * 8.5))
        beatgo = 16 <= b < 41 or 52 <= b < 87
        pump = .010 * np.exp(-((b % 1) * BEAT) * 9) if beatgo else 0
        # A punch in at each hit, with a knock sideways.
        z = 1.015 + .055 * hit + pump; ph = n * 2.4
        M = cv2.getRotationMatrix2D((self.W / 2, self.h / 2), .7 * hit * np.sin(ph * 1.3), z)
        M[0, 2] += 14 * s * hit * np.sin(ph); M[1, 2] += 11 * s * hit * np.cos(ph * 1.7)
        im = cv2.warpAffine(im, M, (self.W, self.h), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_REFLECT)
        # Light: a filmic curve, teal in the shade and warmth in the light, and a glow round what is bright.
        lum = im @ np.array([.2126, .7152, .0722], np.float32)
        im = lum[..., None] + (im - lum[..., None]) * 1.14
        c = np.clip(im, 0, 1); im = c + .32 * (c * c * (3 - 2 * c) - c)
        im += ((1 - lum) ** 3)[..., None] * np.array([-.012, .004, .020], np.float32) + (lum ** 2)[..., None] * np.array([.030, .008, -.022], np.float32)
        q = cv2.resize(np.clip(im - .74, 0, 1), (self.W // 4, self.h // 4), interpolation=cv2.INTER_AREA)
        glow = cv2.GaussianBlur(q, (0, 0), 7 * s) + .8 * cv2.GaussianBlur(q, (0, 0), 24 * s)
        streak = cv2.GaussianBlur(np.clip(q - .1, 0, 1), (0, 0), sigmaX=60 * s, sigmaY=.8) * np.array([.6, .8, 1.5], np.float32)
        im += cv2.resize(glow * .55 + streak * .5, (self.W, self.h))
        shift = int(round(9 * s * max(0, hit - .12)))
        if shift: im[..., 0] = np.roll(im[..., 0], shift, 1); im[..., 2] = np.roll(im[..., 2], -shift, 1)
        im *= self.vig
        im += (np.clip(hit - .45, 0, 1.4) ** 1.5 * .75) * np.array([1, .95, .93], np.float32)
        im += self.grain[n % 6]
        if b < 1.6: im *= smooth(b / 1.6)
        if 41.55 <= b < 42: im *= .0
        if 51.6 <= b < 52: im *= .25
        im = self.titles(np.clip(im, 0, 1), b)
        if 16.1 <= b < 18:
            i = (b - 16.1) * BEAT; im = self.put_logo(im, float(min(ease(i / .06), smooth((18 - b) * BEAT / .1))), 1.75 - .35 * ease(i / .22) + .05 * i, self.h / 2)
        if b >= 88:
            i = (b - 88) * BEAT; im = im * (1 - .35 * smooth(i / .8)) * (1 - smooth((b - BLACK + 1.5) / 1.5))
            im = self.put_logo(im, float(ease(i / .35)), 1.25 + .012 * i - .25 * ease(i / .4), self.h * .42)
            if b > 90:
                k = float(smooth((b - 90) / .8)); L = Image.new('RGBA', (self.W, self.h))
                for text, px, y, col in (('FREE FOR WINDOWS AND LINUX', 38, .60, PAPER), ('github.com/atharvajshinde/Sortie', 30, .69, PINK)):
                    f = self.font(px); sp = 3 * s; self.words(L, text, f, ((self.W - self.width(text, f, sp)) / 2, self.h * y), sp, col, k)
                f = self.font(19, False); tx = 'All footage was rendered by the game.'
                self.words(L, tx, f, ((self.W - self.width(tx, f, s)) / 2, self.h * .90), s, (150, 160, 152), k)
                T = np.asarray(L, np.float32) / 255; im = im * (1 - T[..., 3:]) + T[..., :3] * T[..., 3:]
            im *= smooth((END - b) / 1.2)
        out = np.zeros((self.H, self.W, 3), np.uint8); top = (self.H - self.h) // 2
        out[top:top + self.h] = (np.clip(im, 0, 1) * 255 + .5).astype(np.uint8)
        return out


def main():
    p = argparse.ArgumentParser()
    p.add_argument('shots'); p.add_argument('music'); p.add_argument('out')
    p.add_argument('--size', default='1920x1080', type=lambda v: tuple(map(int, v.split('x'))))
    p.add_argument('--fps', type=int, default=60); p.add_argument('--src-fps', type=float)
    p.add_argument('--fonts', required=True); p.add_argument('--logo', required=True)
    p.add_argument('--crf', type=int, default=16); p.add_argument('--sheet', type=int)
    a = p.parse_args(); a.src_fps = a.src_fps or a.fps
    cv2.setNumThreads(1); film = Film(a); total = int(END * BEAT * a.fps)
    if a.sheet:
        n = a.sheet; tw = 480; th = int(tw * film.h / film.W); im = Image.new('RGB', (tw * 4, th * ((n + 3) // 4)))
        for k in range(n):
            f = film.frame(int((k + .5) * total / n)); top = (film.H - film.h) // 2
            im.paste(Image.fromarray(f[top:top + film.h]).resize((tw, th)), (k % 4 * tw, k // 4 * th))
        im.save(a.out); return
    ff = subprocess.Popen(['ffmpeg', '-y', '-v', 'error', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', f'{film.W}x{film.H}', '-r', str(a.fps), '-i', '-',
        '-i', a.music, '-af', 'loudnorm=I=-14:TP=-1.2:LRA=9', '-ar', '48000', '-c:v', 'libx264', '-preset', 'medium', '-crf', str(a.crf), '-pix_fmt', 'yuv420p',
        '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-c:a', 'aac', '-b:a', '320k', '-shortest', '-movflags', '+faststart', a.out], stdin=subprocess.PIPE)
    jobs = os.cpu_count() or 2
    with ThreadPoolExecutor(jobs) as ex:
        for lo in range(0, total, jobs * 4):
            for f in ex.map(film.frame, range(lo, min(total, lo + jobs * 4))): ff.stdin.write(f.tobytes())
            print(f'\r{min(total, lo + jobs * 4)}/{total}', end='', flush=True)
    ff.stdin.close(); print(); sys.exit(ff.wait())


if __name__ == '__main__': main()
