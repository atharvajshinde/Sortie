"""The trailer's soundtrack, made from nothing but sums: 132 beats a minute, D minor."""
import sys
import numpy as np
from scipy.signal import butter, sosfilt, fftconvolve
from scipy.io import wavfile

SR = 48000
BPM = 132.0
BEAT = 60 / BPM
BEATS = 98
N = int((BEATS * BEAT + 1.0) * SR)
rng = np.random.default_rng(16)
DROP1, BREAK, DROP2, LAST = 16, 42, 52, 88


def hz(m): return 440 * 2 ** ((m - 69) / 12)
def lp(x, f, o=2): return sosfilt(butter(o, min(f, 23000), 'low', fs=SR, output='sos'), x)
def hp(x, f, o=2): return sosfilt(butter(o, f, 'high', fs=SR, output='sos'), x)
def bp(x, a, b, o=2): return sosfilt(butter(o, [a, b], 'band', fs=SR, output='sos'), x)
def t_(s): return np.arange(int(s * SR)) / SR
def noise(s): return rng.standard_normal(int(s * SR))
def saw(f, s, ph=0.0): return 2 * ((f * t_(s) + ph) % 1) - 1


class Bus:
    def __init__(self): self.x = np.zeros((N, 2))
    def add(self, sig, beat, gain=1.0, pan=0.0):
        i = int(round(beat * BEAT * SR))
        if i < 0: sig, i = sig[-i:], 0
        if sig.ndim == 1:
            sig = np.stack([sig * np.sqrt((1 - pan) / 2), sig * np.sqrt((1 + pan) / 2)], 1) * 1.414
        n = min(len(sig), N - i)
        if n > 0: self.x[i:i + n] += sig[:n] * gain


drums, bass, synth, fx = Bus(), Bus(), Bus(), Bus()

# ---- drums
def kick():
    t = t_(.42)
    f = 46 + 170 * np.exp(-t * 38)
    return np.tanh(2.2 * np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 7)) + .35 * hp(noise(.42), 2500) * np.exp(-t * 260)
def snare():
    t = t_(.34)
    return .8 * bp(noise(.34), 900, 9000) * np.exp(-t * 15) + .7 * np.sin(2 * np.pi * 190 * t) * np.exp(-t * 26)
def hat(d): t = t_(.16); return hp(noise(.16), 8000) * np.exp(-t * d)
def tom(m): t = t_(.6); return np.tanh(1.8 * np.sin(2 * np.pi * np.cumsum(hz(m) * (1 + .8 * np.exp(-t * 22))) / SR) * np.exp(-t * 6))
K, SN = kick(), snare()
def groove(a, b, busy):
    for q in range(int((b - a) * 4)):
        beat = a + q / 4
        s = q % 16
        if s in ((0, 4, 8, 12) if busy else (0, 6, 10)): drums.add(K, beat, .95)
        if s in (4, 12): drums.add(SN, beat, .75)
        if busy and s in (7, 15): drums.add(SN, beat, .22)
        drums.add(hat(45 if q % 4 != 2 else 16), beat, .20 if q % 4 == 2 else .11, pan=.35 * (-1) ** q)
groove(DROP1, BREAK - 1, False)
groove(DROP2, LAST - 1, True)
for a, b in ((14, 16), (40.5, 42), (50, 52), (72.5, 74.5), (86, 88)):
    n = int((b - a) * 4)
    for i in range(n): drums.add(tom(50 - i * 12 / n), a + i / 4, .55 * (.5 + i / n), pan=-.5 + i / n)

# ---- bass: a growling line on sixteenths under Dm Bb F C
ROOTS = [38, 34, 41, 36]
def growl(m, s, bright):
    t = t_(s)
    x = saw(hz(m), s) + saw(hz(m) * 1.006, s, .3) + .8 * np.sign(np.sin(2 * np.pi * hz(m) * t))
    x = lp(np.tanh(x * 1.4), 240 + bright * 1900)
    return (x * .55 + .9 * np.sin(2 * np.pi * hz(m) * t)) * np.minimum(1, t * 300) * np.minimum(1, (s - t) * 120)
PAT = [1, 0, 1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 1, 1]
def bassline(a, b, hot):
    for q in range(int((b - a) * 4)):
        if PAT[q % 16]:
            m = ROOTS[(q // 16) % 4] + (12 if q % 16 in (6, 14) else 0)
            bass.add(growl(m, BEAT / 4 * .95, hot * (.35 + .65 * abs(np.sin(q * .39)))), a + q / 4, .5)
bassline(DROP1, BREAK, .7)
bassline(DROP2, LAST, 1.0)

# ---- chords and lead
CH = [[62, 65, 69, 74], [58, 65, 70, 74], [60, 65, 69, 77], [60, 64, 67, 76]]
def super_(m, s, f0, f1):
    out = np.zeros((int(s * SR), 2))
    for i, d in enumerate((-.14, -.09, -.04, .0, .05, .10, .15)):
        v = saw(hz(m + d), s, rng.random())
        out[:, i % 2] += v; out[:, 1 - i % 2] += .4 * v
    n = 24; k = len(out) // n + 1
    e = np.linspace(0, 1, len(out))[:, None]
    return (lp(out.T, f0).T * (1 - e) + lp(out.T, f1).T * e) * .16
def pad(a, b, f0, f1, g):
    bars = int((b - a) / 4)
    for k in range(bars):
        for m in CH[k % 4]:
            s = super_(m, 4 * BEAT, f0 + (f1 - f0) * k / bars, f0 + (f1 - f0) * (k + 1) / bars)
            env = np.minimum(1, t_(4 * BEAT) * 30) * np.minimum(1, (4 * BEAT - t_(4 * BEAT)) * 30)
            synth.add(s * env[:len(s), None], a + 4 * k, g)
pad(0, 16, 220, 1500, .5)
pad(DROP1, 40, 1800, 3500, .55)
pad(DROP2, LAST, 3000, 8000, .8)
def pluck(m, s=.3): t = t_(s); return lp(saw(hz(m), s) + saw(hz(m) * 1.005, s, .5), 4200) * np.exp(-t * 11) * .3
for a, b, g in ((4, 16, .3), (DROP1, BREAK, .55), (DROP2, LAST, .75)):
    for q in range(int((b - a) * 4)):
        c = CH[(q // 16) % 4]
        up = min(1, (q + 8) / 48) if a == 4 else 1
        synth.add(pluck(c[[0, 2, 1, 3, 2, 3, 1, 2][q % 8]] + 12), a + q / 4, g * up, pan=.6 * np.sin(q * .8))
LEAD = [(0, 74, 1.5), (1.5, 77, 1.5), (3, 76, 1), (4, 74, 2), (6, 70, 2), (8, 72, 1.5), (9.5, 77, 1.5), (11, 81, 1), (12, 79, 3), (15, 76, 1)]
def lead(m, s):
    t = t_(s); v = m + .12 * np.sin(2 * np.pi * 5.5 * t) * np.minimum(1, t * 3)
    p = np.cumsum(hz(v)) / SR
    x = sum(2 * ((p * d + o) % 1) - 1 for d, o in ((1, 0), (1.007, .4), (.5, .2)))
    return lp(x, 5200) * np.minimum(1, t * 90) * np.minimum(1, (s - t) * 25) * .16
for start in (DROP2 + 4, DROP2 + 20):
    for b, m, d in LEAD:
        if start + b < LAST: synth.add(lead(m, d * BEAT), start + b, .9)

# ---- impacts, risers and everything that flies
def boom(s=3.2):
    t = t_(s)
    return np.tanh(2.5 * np.sin(2 * np.pi * np.cumsum(28 + 70 * np.exp(-t * 7)) / SR) * np.exp(-t * 1.7)) + .5 * lp(noise(s), 1400) * np.exp(-t * 4)
def braam(m, s=3.0):
    t = t_(s)
    x = sum(saw(hz(m + d), s, rng.random()) for d in (-.1, 0, .1, 12.05, 7))
    return np.tanh(lp(x, 900) * .7) * np.minimum(1, t * 40) * np.exp(-t * 1.0)
def riser(beats):
    s = beats * BEAT; t = t_(s); u = t / s
    return (hp(noise(s), 600) * u ** 2.5 * .35 + np.sin(2 * np.pi * np.cumsum(220 * 2 ** (u * 3)) / SR) * u ** 2 * .15)
def flyby(s=2.2, at=.42):
    t = t_(s); d = np.sqrt(((t - at * s) * 3.4) ** 2 + .12)
    x = bp(noise(s), 250, 5200) * .8 + lp(noise(s), 260) * 1.6
    g = (.34 / d) ** 1.3; p = np.clip((t - at * s) * 3, -1, 1)
    x = np.tanh(x * g * 1.3)
    return np.stack([x * np.sqrt((1 - p) / 2 + .05), x * np.sqrt((1 + p) / 2 + .05)], 1)
def crackle(s): t = t_(s); return np.tanh(3 * lp(noise(s), 480) * (1 + .7 * lp(noise(s), 30) * 8)) * np.minimum(1, t * 2) * np.minimum(1, (s - t) * 6)
for b, g in ((0, .5), (6, .55), (10, .6), (DROP1, 1), (38, .7), (DROP2, 1.1), (74.5, .8), (LAST, 1)): fx.add(boom(), b, g * .8)
for b, m in ((0, 38), (6, 34), (10, 36), (DROP1, 38), (DROP2, 38), (LAST, 38)): fx.add(braam(m), b, .32)
for b, n in ((8, 8), (34, 4), (46, 6), (82, 6)): fx.add(riser(n), b, .8)
for b in (16, 19, 23, 27, 31, 35, 39, 66.5, 71.5, 75.5, 82): fx.add(flyby(), b - .42 * 2.2 / BEAT, .55)
fx.add(crackle(4.2 * BEAT), 10, .4)
# the seeker finds its target, then the rail lets go
t = t_(4.0 * BEAT)
fx.add(np.sin(2 * np.pi * 860 * t + 3 * np.sin(2 * np.pi * 34 * t)) * (.05 + .05 * (t > 2 * BEAT)), 42, .9)
t = t_(2.6); fx.add(np.tanh(2 * bp(noise(2.6), 300, 7000) * np.exp(-t * 1.3)) * np.minimum(1, t * 60), 43.3, .5)
for b in (52, 57, 63.5, 63.8):
    s = 2.6; t = t_(s)
    fx.add(np.tanh(4 * lp(noise(s), 900) * np.exp(-t * 2.6)) + .4 * hp(noise(s), 2500) * np.exp(-t * 14), b, .75)
for i in range(46):  # a hundred rounds a second, thinned to what an ear can count
    s = .09; t = t_(s); fx.add(np.tanh(3 * bp(noise(s), 120, 3500) * np.exp(-t * 55)), 56.1 + i * .06, .34, pan=.2)
for i in range(9): t = t_(.5); fx.add(bp(noise(.5), 700, 5000) * np.exp(-t * 9), 59.1 + i * .33, .25, pan=-.6 + i * .15)
t = t_(3.2); fx.add(np.tanh(5 * lp(noise(3.2), 420) * np.exp(-t * 1.4) * (1 + np.sin(t * 23) * .4)) + hp(noise(3.2), 1500) * np.exp(-t * 20), 67.5, .8)

# ---- mix: the kick ducks everything that sustains
duck = np.ones(N)
env = 1 - .62 * np.exp(-t_(.30) * 11)
for a, b, step in ((DROP1, BREAK - 1, 0), (DROP2, LAST - 1, 1)):
    for q in range(int((b - a) * 4)):
        if q % 16 in ((0, 4, 8, 12) if step else (0, 6, 10)):
            i = int((a + q / 4) * BEAT * SR); duck[i:i + len(env)] = np.minimum(duck[i:i + len(env)], env[:max(0, N - i)])
def gate(x, a, b, g):
    i, j = int(a * BEAT * SR), int(b * BEAT * SR); x[i:j] *= g
gate(bass.x, BREAK, DROP2, 0); gate(synth.x, 15.5, 16, .1); gate(synth.x, 51.5, 52, 0); gate(drums.x, 51.5, 52, 0); gate(fx.x, 51.6, 52, .15)
ir_t = t_(2.4)
ir = np.stack([hp(noise(2.4), 250) * np.exp(-ir_t * 2.9) for _ in 'LR'], 1); ir /= np.sqrt((ir ** 2).sum(0))
send = synth.x * .5 + fx.x * .35 + drums.x * .08
wet = np.stack([fftconvolve(send[:, c], ir[:, c])[:N] for c in (0, 1)], 1)
mix = drums.x * .8 + bass.x * .62 * duck[:, None] + (synth.x * .75 + wet * .45) * duck[:, None] ** .7 + fx.x * .8
mix = np.tanh(hp(mix.T, 26).T * .85)
end = int(BEATS * BEAT * SR); f = int(2.0 * SR)
mix[end - f:end] *= np.linspace(1, 0, f)[:, None] ** 1.5; mix = mix[:end]
wavfile.write(sys.argv[1], SR, (mix / np.abs(mix).max() * .95 * 32767).astype(np.int16))
