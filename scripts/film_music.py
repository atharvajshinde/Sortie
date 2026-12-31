#!/usr/bin/env python3
"""Music of the film in the race with the moon, and of the trailer.

Every sound is computed here from sines and noise: no samples and no known tune.
In the film a clock runs, drums and brass come in as the shadow closes, and
four blows follow the silence after the sun is gone. The trailer has guitars.

  python3 scripts/film_music.py film            data/missions/21_moon_shadow/film.mp3
  python3 scripts/film_music.py trailer|reddit OUT.wav

Needs numpy, and ffmpeg for the MP3.
"""
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np

SR = 48_000
ROOT = Path(__file__).resolve().parents[1]


def hz(note):
    return 440.0 * 2 ** ((note - 69) / 12)


def band(x, low=None, high=None, order=2):
    """Butterworth loudness curve, applied in the spectrum along the first axis."""
    n = 1 << int(np.ceil(np.log2(2 * len(x))))
    w = np.fft.rfftfreq(n, 1 / SR) + 1e-9
    h = np.ones(len(w))
    if low:
        h /= np.sqrt(1 + (low / w) ** (2 * order))
    if high:
        h /= np.sqrt(1 + (w / high) ** (2 * order))
    if x.ndim == 2:
        h = h[:, None]
    return np.fft.irfft(np.fft.rfft(x, n, axis=0) * h, n, axis=0)[: len(x)]


def shape(n, attack, release):
    e = np.ones(n)
    a, r = min(int(attack * SR), n // 2), min(int(release * SR), n // 2)
    if a:
        e[:a] = np.sin(np.linspace(0, np.pi / 2, a)) ** 2
    if r:
        e[-r:] = np.cos(np.linspace(0, np.pi / 2, r)) ** 2
    return e


class Piece:
    def __init__(self, length_s, seed):
        self.n = int(length_s * SR)
        self.dry = np.zeros((self.n, 2))
        self.wet = np.zeros((self.n, 2))
        self.rng = np.random.default_rng(seed)

    def add(self, t, s, gain=1.0, pan=0.0, hall=0.3):
        """`pan` -1 is left; `hall` is the part that the room answers."""
        i = int(round(t * SR))
        s = s[: max(0, self.n - i)] * gain
        a = (pan + 1) * np.pi / 4
        for c, side in enumerate((np.cos(a), np.sin(a))):
            self.dry[i:i + len(s), c] += s * side * 1.414
            self.wet[i:i + len(s), c] += s * side * 1.414 * hall

    def time(self, d):
        return np.arange(int(d * SR)) / SR

    def noise(self, d):
        return self.rng.normal(size=int(d * SR))

    # The instruments.

    def organ(self, note, d, bright=1.0, attack=0.02, release=0.08):
        t, f, s = self.time(d), hz(note), 0.0
        stops = [(0.5, .45), (1, 1), (2, .65), (3, .28 * bright), (4, .34 * bright),
                 (6, .13 * bright), (8, .10 * bright)]
        for k, g in stops:
            if f * k < 7_000:
                for detune in (-.0012, .0011):
                    s = s + g * .5 * np.sin(2 * np.pi * f * k * (1 + detune) * t + self.rng.uniform(0, 6.28))
        return s * shape(len(t), attack, release) * .3

    def strings(self, note, d, attack=0.4, release=0.5, cut=2_200):
        t, s = self.time(d), 0.0
        for detune in np.linspace(-.006, .006, 7):
            phase = hz(note) * (1 + detune) * t + self.rng.uniform()
            phase = phase + .012 * np.sin(2 * np.pi * self.rng.uniform(4.5, 5.8) * t)
            s = s + 2 * (phase % 1) - 1
        return band(s, high=cut) * shape(len(t), attack, release) * .1

    def brass(self, note, d, bite=1.0):
        t, f, s = self.time(d), hz(note), 0.0
        swell = np.clip(t / .16, 0, 1) ** 1.2 * np.exp(-t / (d * .75))
        for k in range(1, 22):
            if f * k < 5_500:
                s = s + np.sin(2 * np.pi * f * k * t + k + .06 * np.sin(2 * np.pi * 5 * t)) / k * swell ** (1 + k * .10 / bite)
        return np.tanh(s * 1.5) * shape(len(t), .012, .25) * .45

    def drum(self, d=1.1, top=95, floor=38, hit=1.0):
        t = self.time(d)
        phase = 2 * np.pi * (floor * t + (top - floor) * .05 * (1 - np.exp(-t / .05)))
        skin = band(self.noise(d), high=1_100) * np.exp(-t / .016)
        return np.tanh(1.5 * (np.sin(phase) * np.exp(-t / (.26 * d)) + hit * skin)) * .8 * shape(len(t), .001, .1)

    def tick(self, high):
        t = self.time(.09)
        f = 2_150 if high else 1_600
        body = np.sin(2 * np.pi * f * t) * .5 + .3 * np.sin(2 * np.pi * f * .37 * t)
        return (body + band(self.noise(.09), 1_800, 6_500) * .25) * np.exp(-t / .011) * shape(len(t), .0007, .02)

    def riser(self, d):
        n = int(d * SR)
        u, x = np.linspace(0, 1, n), self.noise(d)
        return (band(x, 250, 1_100) * u ** 2 * .8 + band(x, 1_500, 5_000) * u ** 4) * .25 * shape(n, .01, .01)

    # From here to one file.

    def cut(self, t, fade=0.03):
        """Everything ends at `t`, the room too; the rest is another piece."""
        self.stop = (int(t * SR), int(fade * SR))

    def played(self, room_s, wet):
        n = int(room_s * SR)
        t = np.arange(n) / SR
        size = 1 << int(np.ceil(np.log2(self.n + n)))
        out = self.dry.copy()
        for c in range(2):
            ir = band(self.noise(room_s), 120, 4_200) * np.exp(-6.9 * t / room_s)
            ir /= np.sqrt((ir ** 2).sum())
            out[:, c] += wet * np.fft.irfft(np.fft.rfft(self.wet[:, c], size) * np.fft.rfft(ir, size), size)[: self.n]
        if hasattr(self, "stop"):
            i, f = self.stop
            out[i - f:i] *= np.cos(np.linspace(0, np.pi / 2, f))[:, None] ** 2
            out[i:] = 0
        return out


def loud(x, a, b):
    return np.sqrt((x[int(a * SR):int(b * SR)] ** 2).mean())


def master(x, peak=.84):
    """Rounds the tallest peaks with a limiter that sees them coming, never by
    clipping."""
    # What nobody hears but a loudspeaker suffers from.
    x = band(x, 28, 14_000)
    hop = 48
    tall = np.abs(x).max(axis=1)
    tall = np.pad(tall, (0, -len(tall) % hop)).reshape(-1, hop).max(axis=1)
    reach = 8
    held = np.stack([np.roll(tall, k) for k in range(-reach, reach + 1)]).max(axis=0)
    gain = np.minimum(1, peak / np.maximum(held, 1e-9))
    w = np.hanning(2 * reach + 1)
    gain = np.convolve(np.pad(gain, reach, mode="edge"), w / w.sum(), mode="valid")
    return x * np.interp(np.arange(len(x)), np.arange(len(gain)) * hop + hop / 2, gain)[:, None]


def write_wav(path, x):
    with wave.open(str(path), "wb") as f:
        f.setnchannels(2)
        f.setsampwidth(2)
        f.setframerate(SR)
        f.writeframes((np.clip(x, -1, 1) * 32_767).astype("<i2").tobytes())


# Bars of 2 s in D minor; the last four seconds wait on the dominant.
ROOTS = [38, 38, 34, 34, 43, 43, 41, 41, 45, 45]
CHORDS = {38: [62, 65, 69], 34: [62, 65, 70], 43: [62, 67, 70], 41: [60, 65, 69], 45: [61, 64, 69]}


OUT, CHORD = 20.0, 22.0


def chase():
    """Up to the moment the sun goes out: 120 beats a minute, cuts as in film.ron."""
    cuts = [4, 6.5, 8.5, 10.5, 12, 13, 14, 15, 16, 16.5, 17, 17.5, 18, 18.5, 19]
    out = OUT
    b = Piece(33.0, 7)

    def force(t):
        return .46 + .54 * (t / out) ** 1.4

    # The clock: always there, twice as fast when the shadow is near.
    for k in range(int(out * 8)):
        t = k / 8
        step = 4 if t < 8 else 2 if t < 15 else 1
        if k % step == 0:
            strong = k % 8 == 0
            b.add(t, b.tick(strong), (.62 if strong else .38) * (.8 + .5 * force(t)), -.35 if k // step % 2 else .35, .5)
    for i, root in enumerate(ROOTS):
        t0, chord_notes = 2.0 * i, CHORDS[ROOTS[i]]
        g = force(t0)
        b.add(t0, b.organ(root, 2.06, .35, .04, .1), 1.0 * g + .12)
        if t0 >= 4:
            pattern = [chord_notes[0], chord_notes[2], chord_notes[1], chord_notes[2] + (12 if t0 >= 10 else 0)]
            step = .25 if t0 < 12 else .125
            for j in range(int(2 / step)):
                lift = 12 if t0 >= 16 else 0
                b.add(t0 + j * step, b.organ(pattern[j % 4] + lift, step * 1.25, .7, .008, .05), .62 * g, .35 * (-1) ** j, .5)
        if t0 >= 8:
            for m in chord_notes:
                b.add(t0, b.strings(m, 2.3, .3, .3, 1_600 + 1_400 * g), 1.0 * g, .4, .6)
                if t0 >= 14:
                    b.add(t0, b.strings(m + 12, 2.3, .3, .3, 3_000), .6 * g, -.4, .6)
    # The engine: low strokes, first on the beat, then between.
    for k in range(64, 160):
        t = k / 8
        place = k % 8
        accent = 1.0 if place == 0 else .7 if place in (3, 6) else .32
        if t < 11 and place % 2:
            continue
        root = ROOTS[int(t // 2)]
        b.add(t, b.strings(root + 12, .15, .004, .06, 500 + 2_000 * force(t)), 2.2 * accent * force(t), 0, .2)
        b.add(t, b.strings(root, .15, .004, .06, 900), 1.9 * accent * force(t), 0, .1)
        if t >= 11 and accent > .5:
            b.add(t, b.drum(.5, 115, 48, .7), .62 * accent * force(t))
    # Brass where the picture cuts.
    ends = cuts[1:] + [20]
    for c, e in zip(cuts, ends):
        g, root = max(.42, force(c)), ROOTS[int(c // 2)]
        b.add(c, b.drum(1.5, 90, 36), 1.15 * g, 0, .5)
        if c >= 6:
            d = max(1.0, e - c + .2)
            b.add(c, b.brass(root, d), 1.0 * g, -.2, .5)
            b.add(c, b.brass(root + 7, d), .55 * g, .25, .5)
            b.add(c, b.brass(root - 12, d), .7 * g, 0, .3)
    # From 12 s on it drives: a heavy drum on each beat, one between, and
    # skins that run in sixteenths under it all.
    for k in range(16):
        t = 12 + k / 2
        b.add(t, b.drum(.9, 105, 40, 1.2), .95 * force(t), 0, .3)
        b.add(t + .375, b.drum(.5, 120, 52, .8), .55 * force(t), .2, .3)
    for k in range(64):
        t = 12 + k / 8
        if t >= 16 or k % 4 != 0:
            b.add(t, b.drum(.28, 210, 95, .5), (.16 + .16 * (k % 3 == 0)) * force(t), .5 * (-1) ** k, .3)
    # The last two seconds: a roll, and a line that only climbs.
    for j in range(16):
        b.add(18 + j / 8, b.drum(.4, 125, 58, .8), .30 + .045 * j, .3 * (-1) ** j)
    for j, m in enumerate([69, 70, 73, 76, 77, 79, 81, 82]):
        b.add(18 + j / 4, b.brass(m, .5, .8), .30 + .035 * j, .1, .6)
    b.add(15, b.riser(5), 1.0, 0, .4)
    # It stops at once: the end falls with the picture, not after it.
    b.cut(out + .01)
    return b.played(2.4, .38)


def ending():
    """What follows the silence: four blows, each lower, and a lone tick after
    each of them."""
    a = Piece(33.0, 8)
    for i, root in enumerate([38, 36, 34, 33]):
        t = CHORD + 2.5 * i
        a.add(t, a.drum(2.2, 85, 30), 1.4, 0, .7)
        for m, g in ((root - 12, .9), (root, .9), (root + 7, .55)):
            a.add(t, a.brass(m, 3.2, .9), g, 0, .6)
        a.add(t, a.organ(root - 12, 2.5, .3, .01, .9), 1.5)
        a.add(t, a.organ(root, 2.5, .5, .01, .9), 1.1)
        for m in (root + 12, root + 19, root + 24):
            a.add(t, a.strings(m, 2.5, .05, 1.2, 1_400), 1.1, .3 * (-1) ** m, .8)
        a.add(t + 1.25, a.tick(True), 1.0, 0, 1.0)
        a.add(t + 1.5, a.riser(1.0), .45 + .1 * i, 0, .5)
    return a.played(5.0, .6)


def film():
    before, after = chase(), ending()
    before *= .20 / loud(before, 17, 20)
    after *= .40 / loud(after, CHORD + .2, CHORD + 9)
    # Gone with the picture.
    end, stop = int(1.8 * SR), int(31.9 * SR)
    after[stop - end:stop] *= np.cos(np.linspace(0, np.pi / 2, end))[:, None] ** 2
    after[stop:] = 0
    return master(before + after)[: int(32.2 * SR)]


def breath(p, t, d, out):
    low, high = (300, 1_300) if out else (800, 2_800)
    p.add(t, band(p.noise(d), low, high) * np.sin(np.linspace(0, np.pi, int(d * SR))) ** 1.6, .035, 0, .15)


def saw(p, note, t, spread, voices):
    """Saw teeth beside each other, a little out of tune."""
    s = 0.0
    for cents in np.linspace(-spread, spread, voices):
        s = s + 2 * ((hz(note + cents / 100) * t + p.rng.uniform()) % 1) - 1
    return s / voices ** .5


def guitar(p, note, d, muted):
    """A power chord through an amplifier driven far too hard; muted by the hand on the bridge if short."""
    t = p.time(d)
    s = saw(p, note, t, 5, 2) + .8 * saw(p, note + 7, t, 6, 2) + .6 * saw(p, note + 12, t, 6, 2)
    s = band(s, 110, 1_500 if muted else 3_200)
    s = s * (np.exp(-t / .055) if muted else .55 + .45 * np.exp(-t / .3))
    return band(np.tanh(7 * s), 95, 4_300, 3) * shape(len(t), .002, .018 if muted else .05) * .34


def bass(p, note, d):
    t = p.time(d)
    s = saw(p, note, t, 14, 3)
    s = np.tanh(2.6 * band(s, 30, 750)) * .5 + .7 * np.sin(2 * np.pi * hz(note) * t)
    return s * shape(len(t), .003, .03) * .6


def kick(p):
    t = p.time(.34)
    phase = 2 * np.pi * (47 * t + 150 * .028 * (1 - np.exp(-t / .028)))
    click = band(p.noise(.34), 1_800, 7_000) * np.exp(-t / .004)
    return np.tanh(2.4 * np.sin(phase) * np.exp(-t / .13) + .7 * click) * shape(len(t), .0006, .05)


def snare(p):
    t = p.time(.30)
    skin = np.sin(2 * np.pi * (188 * t + 1.6 * (1 - np.exp(-t / .012)))) * np.exp(-t / .055)
    wires = band(p.noise(.30), 900, 8_500) * (np.exp(-t / .075) + .5 * np.exp(-t / .012))
    return np.tanh(1.3 * skin + 1.1 * wires) * shape(len(t), .0006, .06) * .8


def hat(p, open_=False):
    d = .16 if open_ else .045
    t = p.time(d)
    return band(p.noise(d), 6_500, 13_000) * np.exp(-t / (.06 if open_ else .012)) * shape(len(t), .0005, .01) * .5


def lead(p, note, d):
    """The tune: a wall of saws with its octave."""
    t = p.time(d)
    s = saw(p, note, t, 11, 5) + .5 * saw(p, note + 12, t, 13, 5) + .35 * saw(p, note - 12, t, 8, 3)
    return band(np.tanh(.8 * s), 260, 5_200) * shape(len(t), .012, .07) * .26


def fall(p, d=1.6):
    """A blow that sinks under everything."""
    t = p.time(d)
    return np.tanh(1.8 * np.sin(2 * np.pi * (31 * t + 75 * .30 * (1 - np.exp(-t / .30))))) * np.exp(-t / (.45 * d)) * shape(len(t), .001, .2)


def crash(p, d=1.8):
    t = p.time(d)
    return band(p.noise(d), 3_000, 12_000) * np.exp(-t / .45) * shape(len(t), .001, .2) * .4


# Two bars of four beats in sixteenths: steps of the scale above the root, M muted and O open; "." rests.
RIFF = ["0M", "0M", ".", "0M", "0M", ".", "0O", ".", "0M", "0M", "3O", ".", "0M", "0M", "1O", ".",
        "0M", "0M", ".", "0M", "0M", ".", "0O", ".", "5O", ".", "3O", ".", "1O", ".", "0M", "0M"]
# Note and beats, 16 beats long, over D and then B flat and C.
TUNE = [[(74, 3), (77, 1), (76, 2), (72, 2), (74, 2), (70, 2), (72, 2), (79, 2)],
        [(74, 3), (77, 1), (81, 2), (79, 2), (77, 2), (74, 2), (76, 1), (79, 1), (84, 2)]]


def toned(x, points):
    """Turns up and down by pitch: (Hz, dB) points, straight lines between them."""
    f = np.fft.rfftfreq(len(x), 1 / SR)
    db = np.interp(np.log(np.maximum(f, 10)), [np.log(h) for h, _ in points], [d for _, d in points])
    return np.fft.irfft(np.fft.rfft(x, axis=0) * 10 ** (db / 20)[:, None], len(x), axis=0)


def trailer(which="trailer"):
    """150 beats a minute: guitars, drums and a tune. The order of the shots, in trailer.py, says where it
    strikes. An ejection has half the drums and all of the tune; the last sixteen beats climb until it stops."""
    from trailer import BEAT, CARD_FRAMES, CUTS, FPS

    beat = BEAT / FPS
    hits, at = [], 0.0
    for scene, _, beats, *_ in CUTS[which]:
        hits.append((at, scene))
        at += beats
    begin = next(b for b, scene in hits if scene not in ("start", "moon"))
    stop = next(b for b, scene in hits if b > begin and scene == "moon")
    held = [b for b, scene in hits if scene == "eject"]
    held = (held[0], next(b for b, scene in hits if b > held[0] and scene != "eject")) if held else (stop, stop)
    length = at * beat + CARD_FRAMES[which] / FPS
    drums, tones = Piece(length + 1, 11), Piece(length + 1, 13)
    kicks = []

    def step_of(b):
        """It gets fuller and louder in three steps, up to the quick cuts at the end."""
        return min(int(3 * (b - begin) / (stop - 16 - begin)), 3) if stop - begin > 48 else 3

    def root(b):
        """Of the guitars: eight beats of D, four of B flat, four of C."""
        place = (b - begin) % 16
        return 38 if place < 8 else 34 if place < 12 else 36

    def boom(b, g=1.0):
        kicks.append((b * beat, g))
        drums.add(b * beat, kick(drums), .95 * g, 0, .05)

    # Quiet: a heart, one tick to each two of its beats, and what comes.
    for k in range(int(begin)):
        if k % 2 == 0:
            drums.add(k * beat, drums.tick(k % 4 == 0), .75, .25 * (-1) ** (k // 2), .8)
            for late, g in ((0, .55), (.62, .38)):
                drums.add((k + late) * beat, drums.drum(.5, 62, 38, .15), g, 0, .3)
    tones.add(0, tones.organ(26, begin * beat, .3, .8, .02), .8)
    tones.add(1.0, tones.riser(begin * beat - 1.0), 1.9, 0, .3)
    for b, d, o in [(.8, .9, False), (3.4, 1.1, True), (6.4, .8, False), (8.8, .9, True)]:
        breath(drums, b * beat, d * .9, o)

    for k in range(int(round((stop - begin) * 4))):
        b = begin + k / 4
        t, place = b * beat, k % 16
        calm, climbs = held[0] <= b < held[1], b >= stop - 16
        away = b - begin
        if calm:
            place = int((b - held[0]) * 4) % 32
            if place in (0, 10, 22):
                boom(b, 1.0 if place == 0 else .7)
            if place == 16:
                drums.add(t, snare(drums), 1.0, 0, 1.2)
        elif climbs:
            if place % 4 == 0:
                boom(b)
            left = (stop - b) * 4
            if left > 32 and place % 4 == 0 or 32 >= left > 16 and place % 2 == 0 or left <= 16:
                drums.add(t, snare(drums), .32 + .40 * (1 - left / 64), .15 * (-1) ** k, .4)
        else:
            if place in ((0, 3, 6, 10) if k // 16 % 2 == 0 else (0, 3, 8, 10, 11)):
                boom(b, 1.0 if place in (0, 10) else .8)
            if place in (4, 12):
                drums.add(t, snare(drums), .95, 0, .45)
            elif place in (7, 15):
                drums.add(t, snare(drums), .16, .2, .2)
            if k % 64 >= 60:
                drums.add(t, drums.drum(.4, 210 - 30 * (k % 4), 80 - 8 * (k % 4), .8), .7, .6 - .4 * (k % 4), .4)
        # Two more layers of drums, one with each step: claps and toms, then a ride and a snare that rolls.
        if step_of(b) >= 1 and not calm:
            if place in (4, 12):
                drums.add(t, band(drums.noise(.16), 900, 5_000) * np.exp(-drums.time(.16) / .05), .8, -.2, .5)
            if place in (6, 9, 14):
                drums.add(t, drums.drum(.35, 260 - 12 * place, 95, .9), .6, .5 - .1 * place, .3)
        if step_of(b) >= 2 and not calm:
            if k % 2 == 0:
                drums.add(t, hat(drums, True), .42, .5, .15)
            if place in (2, 10, 11, 15):
                drums.add(t, snare(drums), .34, -.3, .3)
        if not calm:
            drums.add(t, hat(drums, place % 4 == 2), .55 if place % 4 == 2 else .34 if k % 2 == 0 else .20, .3 * (-1) ** k, .1)
        # Guitars left and right, never quite the same, with the bass under them.
        low = root(b)
        step = RIFF[int(k) % 32]
        if calm:
            if (b - begin) % 4 == 0 or b == held[0]:
                long = min(4 - (b - begin) % 4, held[1] - b)
                for side in (-.85, .85):
                    tones.add(t, guitar(tones, low, long * beat, False), .62, side, .5)
                tones.add(t, bass(tones, low - 12 if low > 36 else low, long * beat), .8, 0, .1)
        elif climbs:
            up = int((b - (stop - 16)) // 4) * 1 + (2 if stop - b <= 4 else 0)
            for side in (-.85, .85):
                tones.add(t, guitar(tones, 38 + up, .11, k % 4 != 0), .85 if k % 4 == 0 else .7, side, .12)
            tones.add(t, bass(tones, 26 + up, .095), .85, 0, .05)
        elif step != ".":
            note, muted = low + int(step[0]), step[1] == "M"
            for side in (-.85, .85):
                tones.add(t, guitar(tones, note, .095 if muted else .195, muted), .9 if muted else .95, side, .12)
            tones.add(t, bass(tones, note - 12 if note > 36 else note, .095 if muted else .19), .85, 0, .05)
        # Quick notes far above, from the second sixteen beats on.
        if away >= 16 and not calm:
            run = {38: (74, 81, 77, 86), 34: (70, 77, 74, 82), 36: (72, 79, 76, 84)}[low][k % 4]
            t1 = tones.time(.14)
            pluck = band(saw(tones, run, t1, 9, 3), 500, 6_000) * np.exp(-t1 / .045) * shape(len(t1), .002, .02)
            tones.add(t, pluck, .13, .7 * (-1) ** k, .8)

    # The tune comes with the third sixteen beats, and again over the ejection.
    b, turn = begin + 32, 0
    while b < stop - 16:
        for note, beats in TUNE[turn % 2]:
            long = min(beats, stop - 16 - b)
            if long > 0:
                tones.add(b * beat, lead(tones, note, long * beat + .03), .95, 0, .6)
                tones.add(b * beat, tones.brass(note - 12, long * beat + .1, 1.1), .55, -.2, .6)
            b += beats
        turn += 1
    # The short one opens with the black sun: a blow at once.
    if hits[0][1] == "moon":
        drums.add(0, fall(drums, 2.2), 1.3, 0, .4)
        for m, g in ((26, .9), (38, 1.0), (45, .7), (50, .5)):
            drums.add(0, drums.brass(m, begin * beat, 1.2), .9 * g, 0, .6)
    # Each new scene is a blow, each cut in it a smaller one.
    for (b, scene), before in zip(hits, [None] + [s for _, s in hits]):
        if not begin <= b < stop:
            continue
        t, last = b * beat, b >= stop - 16
        if scene != before and not last:
            drums.add(t, crash(drums), .8, .2, .5)
            drums.add(t, fall(drums), .75 if b > begin else 1.3, 0, .2)
            for m, g in ((0, 1.0), (7, .7), (12, .6)):
                tones.add(t, tones.brass(root(b) + m, .9, 1.3), .8 * g, .3 * (m - 6) / 6, .6)
        elif not last:
            drums.add(t, drums.drum(.6, 120, 50, 1.0), .5, 0, .4)
    if held[0] < stop:
        tones.add((held[0] - 4) * beat, tones.riser(4 * beat), 1.5, 0, .3)
    for j in range(16):
        b = stop - 8 + j / 2
        tones.add(b * beat, tones.brass(62 + [0, 1, 3, 5, 6, 8, 10, 12, 12, 13, 15, 17, 18, 20, 22, 24][j], .26, 1.1), .55 + .03 * j, .2 * (-1) ** j, .5)
    tones.add((stop - 16) * beat, tones.riser(16 * beat), 2.4, 0, .4)
    drums.cut(stop * beat + .01, .012)
    tones.cut(stop * beat + .01, .012)
    # Everything that sounds long makes room for the kick.
    room = np.ones(tones.n)
    for t, g in kicks:
        i = int(t * SR)
        dip = 1 - .55 * g * np.exp(-np.arange(int(.22 * SR)) / SR / .07)
        room[i:i + len(dip)] = np.minimum(room[i:i + len(dip)], dip[: tones.n - i])
    before = drums.played(1.1, .22) * 1.05 + tones.played(1.6, .24) * room[:, None] * .80

    e = Piece(length + 1, 12)
    blows = [b for b, scene in hits if b > stop] + [at]
    if blows[0] - stop > 6:
        breath(e, (stop + 3.0) * beat, .9, False)
        breath(e, (stop + 5.4) * beat, 1.0, True)
    lows = (38, 34, 36, 38)[-len(blows):]
    for i, (b, low) in enumerate(zip(blows, lows)):
        t, last = b * beat, i == len(blows) - 1
        d = 4.6 if last else 2.3
        e.add(t, e.drum(2.4, 85, 30), 1.5, 0, .7)
        e.add(t, fall(e, 2.0), .9, 0, .2)
        for m, g in ((low - 12, .9), (low, .9), (low + 7, .55)):
            e.add(t, e.brass(m, d + .6, .9), g, 0, .6)
        for side in (-.8, .8):
            e.add(t, guitar(e, low, d, False) * np.exp(-e.time(d) / 1.4), .8, side, .6)
        e.add(t, e.organ(low - 12, d, .3, .01, .8), 1.4)
        e.add(t, e.organ(low, d, .5, .01, .8), 1.0)
        for m in (low + 12, low + 19, low + 24):
            e.add(t, e.strings(m, d, .05, 1.0, 1_400), 1.0, .3 * (-1) ** m, .8)
        e.add(t + 3 * beat, e.tick(True), .9, 0, 1.0)
    after = e.played(4.5, .6)
    # A phone plays little below 200 Hz: less there, more where guitars and snares are.
    before = toned(before, [(30, -8), (70, -6), (130, -3), (250, 2), (700, 4), (1_800, 4), (4_000, 1), (12_000, 1)])
    after = toned(after, [(30, -4), (120, -2), (300, 2), (3_000, 4), (12_000, 4)])
    if stop - begin > 48:
        third = (stop - 16 - begin) / 3
        at_beats = [begin]
        levels = [.42]
        for n, g in ((1, .60), (2, .80), (3, 1.0)):
            at_beats += [begin + n * third - 1, begin + n * third]
            levels += [levels[-1], g]
        before[int(begin * beat * SR):] *= np.interp(np.arange(before.shape[0]) / SR / beat, at_beats, levels)[int(begin * beat * SR):, None]
    before *= .30 / loud(before, (stop - 16) * beat, stop * beat)
    after *= .30 / loud(after, blows[0] * beat, blows[-1] * beat + 3)
    # Drives the loud part a little into its own ceiling, as a tape would.
    x = master(np.tanh(1.15 * before) + after, .86)[: int(length * SR)]
    end = int(1.2 * SR)
    x[-end:] *= np.cos(np.linspace(0, np.pi / 2, end))[:, None] ** 2
    return x


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in PIECES:
        sys.exit(__doc__)
    out = Path(sys.argv[2])
    x = PIECES[sys.argv[1]]()
    level = [f"{20 * np.log10(loud(x, s, s + 1) + 1e-6):.0f}" for s in range(len(x) // SR)]
    print("dB of each second:", *level)
    print(f"peak {20 * np.log10(np.abs(x).max()):.1f} dB")
    if out.suffix == ".wav":
        write_wav(out, x)
        return
    raw = out.with_suffix(".wav")
    write_wav(raw, x)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", raw, "-map_metadata", "-1", "-fflags", "+bitexact",
                    "-c:a", "libmp3lame", "-b:a", "192k", out], check=True)
    raw.unlink()


PIECES = {"film": film, "trailer": trailer, "reddit": lambda: trailer("reddit")}

if __name__ == "__main__":
    main()
