"""Trace a ridge from both sides in one CUDA context."""
from pathlib import Path
from struct import pack
from subprocess import check_output

worker = Path(__file__).resolve().parents[2] / "target/release/sortie-rtx"
grid = [0, 0, 50, 0, 0] * 5
data = pack("<If25f6f", 5, 10, *grid, 1, 1, 0, -1, 1, 0)
light = check_output([worker], input=data, timeout=30)
assert light == bytes([0, 0, 255, 255, 255] * 5 + [255, 255, 255, 0, 0] * 5), light
