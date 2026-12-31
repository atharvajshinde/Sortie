#!/usr/bin/env python3
"""Makes the sound files of the radio calls in data/radio/lines.ron.

    python3 -m venv .cache/radio/venv
    .cache/radio/venv/bin/pip install piper-tts onnx faster-whisper
    .cache/radio/venv/bin/python scripts/radio_voices.py [--all]

Only missing files are made, and files that no line needs are removed; --all
makes every file again. Needs cargo and ffmpeg. The voice models (260 MB) are
downloaded once into .cache/radio.

All voices come from Piper models that anybody may use for anything:
  wingman  en_US-joe-medium, recorded for speech programs, CC0
  control  en_US-libritts-high, CC BY 4.0. Five of its 904 speakers are
           averaged, so the voice belongs to nobody.
  jet      the same model, five other speakers. It speaks inside the helmet,
           so it does not go over the radio.
A speech recogniser listens to every line. It is spoken again until the
recogniser has understood it, and the best attempt is kept. The models speak a
little differently each time, so a new run does not give the same bytes.
"""

import argparse
import difflib
import re
import subprocess
import urllib.request
import warnings
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

warnings.filterwarnings("ignore", category=DeprecationWarning)

import numpy as np
import onnx
import onnxruntime
from faster_whisper import WhisperModel
from piper import PiperVoice, SynthesisConfig

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / ".cache/radio"
MODELS = "https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US"
# Speakers of the big model whose average speaks, and its place in the model.
BLENDS = {"control": (0, [12, 13, 18, 21, 23]), "jet": (1, [9, 30, 45, 53, 56])}
# Longer is slower. A wingman in a fight speaks faster than a teacher.
PACE = {"control": 0.97, "wingman": 0.88, "jet": 0.95}
RATE = 16_000
TRIES = 6
WORKERS = 4
GOOD = 0.93
WORDS = (
    "zero one two three four five six seven eight nine ten eleven twelve"
).split()
SPELLED = {
    "three thousand five hundred": "3500",
    "five thousand": "5000",
    "three thousand": "3000",
    "one hundred and fifty": "150",
    "one hundred and sixty": "160",
    "six hundred": "600",
    "two hundred": "200",
    "thirty": "30",
    "zero nine zero": "090",
    "zero point nine five": "0.95",
    "metre": "meter",
    "grey": "gray",
}


def model(folder, name):
    path = CACHE / f"{name}.onnx"
    for suffix in ("", ".json"):
        to = Path(f"{path}{suffix}")
        if not to.exists():
            CACHE.mkdir(parents=True, exist_ok=True)
            part = to.with_name(to.name + ".part")
            urllib.request.urlretrieve(f"{MODELS}/{folder}/{to.name}", part)
            part.rename(to)
    return path


def voice_of(path, config=None):
    """A voice that takes two threads, since several lines are made at once."""
    voice = PiperVoice.load(path, config_path=config)
    one = onnxruntime.SessionOptions()
    one.intra_op_num_threads = 2
    voice.session = onnxruntime.InferenceSession(
        str(path), one, providers=["CPUExecutionProvider"])
    return voice


def blended():
    """The big model, with the average speakers in their places."""
    source = model("libritts/high", "en_US-libritts-high")
    net = onnx.load(source)
    table = next(i for i in net.graph.initializer if i.name == "emb_g.weight")
    speakers = onnx.numpy_helper.to_array(table).copy()
    means = {at: speakers[of].mean(axis=0) for at, of in BLENDS.values()}
    for at, mean in means.items():
        speakers[at] = mean
    table.CopyFrom(onnx.numpy_helper.from_array(speakers, table.name))
    path = CACHE / "control.onnx"
    onnx.save(net, path)
    return voice_of(path, f"{source}.json")


def resampled(x, rate, to):
    """Band-limited resampling through the spectrum."""
    n = round(len(x) * to / rate)
    spectrum = np.fft.rfft(x)
    keep = min(len(spectrum), n // 2 + 1)
    out = np.zeros(n // 2 + 1, complex)
    out[:keep] = spectrum[:keep]
    return np.fft.irfft(out, n) * n / len(x)


def trimmed(x, rate):
    """Without the silence at both ends."""
    step = rate // 100
    level = np.array([np.abs(x[i : i + step]).max() for i in range(0, len(x), step)])
    loud = np.flatnonzero(level > 0.03 * level.max())
    return x[max(loud[0] - 2, 0) * step : (loud[-1] + 5) * step]


def over_the_radio(x, rng):
    """The sound of a set: a narrow band, driven hard, with hiss and a click
    of the squelch at the end."""
    x = np.concatenate([np.zeros(RATE // 25), x, np.zeros(RATE // 12)])
    hz = np.fft.rfftfreq(len(x), 1 / RATE)
    band = 1 / (1 + (280 / np.maximum(hz, 1)) ** 6) / (1 + (hz / 3_700) ** 10)
    x = np.fft.irfft(np.fft.rfft(x) * band, len(x))
    # Loud and quiet words come closer together.
    power = np.convolve(x * x, np.ones(RATE // 20) / (RATE // 20), "same")
    x = x / (np.sqrt(power) + 0.15 * np.sqrt(power.max()))
    x = np.tanh(0.9 * x)
    hiss = np.fft.irfft(np.fft.rfft(rng.normal(size=len(x))) * band, len(x))
    x = x + 0.012 * hiss
    x[-RATE // 20 :] += 0.10 * hiss[-RATE // 20 :]
    edge = np.linspace(0, 1, RATE // 200)
    x[: len(edge)] *= edge
    x[-len(edge) :] *= edge[::-1]
    return 0.7 * x / np.abs(x).max()


def plain(text):
    """Letters and digits only, with numbers and spelling as the recogniser
    writes them."""
    text = text.lower()
    for ours, theirs in SPELLED.items():
        text = text.replace(ours, theirs)
    text = text.replace("o'clock", " oclock").replace(":00", " oclock")
    text = re.sub(r"(\d),(\d)", r"\1\2", text)
    text = re.sub(r"\b(\d|1[0-2])\b", lambda m: WORDS[int(m[1])], text)
    return re.sub(r"[^a-z0-9]", "", text)


def main():
    parser = argparse.ArgumentParser(description="Makes the voices of the radio.")
    parser.add_argument("--all", action="store_true", help="make every file again")
    args = parser.parse_args()

    listing = subprocess.run(
        ["cargo", "run", "-q", "--locked", "-p", "sortie-audio", "--example", "radio_lines"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout
    lines = [row.split("\t") for row in listing.splitlines()]
    lines = [(Path(f).resolve(), voice, words) for f, voice, words in lines]
    wanted = {f for f, _, _ in lines}
    for voice in PACE:
        for old in (ROOT / "data/radio" / voice).glob("*.mp3"):
            if old.resolve() not in wanted:
                old.unlink()
                print("removed", old.name)
    todo = [row for row in lines if args.all or not row[0].exists()]
    if not todo:
        print("Nothing to do.")
        return

    big = blended()
    voices = {
        "control": big,
        "jet": big,
        "wingman": voice_of(model("joe/medium", "en_US-joe-medium")),
    }
    ears = WhisperModel("base.en", compute_type="int8", cpu_threads=2,
                        num_workers=WORKERS, download_root=str(CACHE))

    def understood(x):
        heard, _ = ears.transcribe(x.astype(np.float32), language="en", beam_size=1,
                                   initial_prompt="Fighter pilots on the radio.")
        return " ".join(s.text.strip() for s in heard)

    def make(row):
        path, voice, words = row
        best = (-1.0, None, "")
        for attempt in range(TRIES):
            how = SynthesisConfig(length_scale=PACE[voice],
                                  speaker_id=BLENDS[voice][0] if voice in BLENDS else None)
            chunks = list(voices[voice].synthesize(words, how))
            x = np.concatenate([c.audio_float_array for c in chunks])
            rate = chunks[0].sample_rate
            x = resampled(trimmed(x, rate), rate, RATE)
            if voice == "jet":
                x = 0.7 * x / np.abs(x).max()
            else:
                x = over_the_radio(x, np.random.default_rng(attempt))
            text = understood(x)
            score = difflib.SequenceMatcher(None, plain(words), plain(text)).ratio()
            if score > best[0]:
                best = (score, x, text)
            if score >= GOOD:
                break
        path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            ["ffmpeg", "-loglevel", "error", "-y", "-f", "f32le", "-ar", str(RATE), "-ac", "1",
             "-i", "-", "-map_metadata", "-1", "-c:a", "libmp3lame", "-b:a", "32k", str(path)],
            input=best[1].astype("<f4").tobytes(), check=True,
        )
        print(f"{best[0]:.2f}\t{voice}\t{words}\t{best[2]}", flush=True)
        return best[0]

    with ThreadPoolExecutor(WORKERS) as pool:
        scores = list(pool.map(make, todo))
    good = sum(s >= GOOD for s in scores)
    print(f"{len(scores)} files, {good} of them understood word for word or nearly so.")


if __name__ == "__main__":
    main()
