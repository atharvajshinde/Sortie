#!/usr/bin/env python3
"""Writes the F-16C's angle-of-attack tables into data/aircraft/f16c/aircraft.ron.

Every number below is copied from table III of NASA Technical Paper 1538
(Nguyen et al., 1979, ntrs.nasa.gov/citations/19800005879): low-speed wind
tunnel, sideslip 0 unless said, moments about 35% of the chord. "lef0" is with
the leading-edge flaps up, the rest with them 25 degrees down. The jet moves
them by itself, so each angle uses the mix the flight computer would set.

Run from the repository root after changing anything here.
"""
import math
import re

A = [-20, -15, -10, -5, 0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 70, 80, 90]
CX = [-.0933, -.0978, -.0982, -.0784, -.0489, -.0066, .0490, .1072, .1283, .1300, .1536, .1605, .1552, .1382, .1281, .1200, .1147, .1025, .0821, .0864]
CZ = [1.116, .959, .692, .287, -.025, -.367, -.750, -1.112, -1.418, -1.658, -2.008, -2.200, -2.328, -2.311, -2.326, -2.252, -2.208, -2.134, -2.004, -2.140]
CM = [.0127, -.0755, -.1025, -.0744, -.0598, -.0498, -.0437, -.0407, -.0342, -.0507, -.0459, -.0605, -.0835, -.0923, -.0826, -.0738, -.1414, -.3216, -.4678, -.6184]
CX_LEF0 = [-.0181, -.0193, -.0224, -.0196, -.0202, -.0033, .0099, .0224]
CZ_LEF0 = [1.256, 1.035, .725, .248, -.100, -.428, -.774, -1.139]
CM_LEF0 = [-.0503, -.1012, -.0647, -.0387, -.0267, -.0128, -.0016, .0323]
# Whole tail 25 degrees nose down and nose up.
CM_DOWN = [-.2093, -.3079, -.3391, -.2741, -.2527, -.2562, -.2554, -.2157, -.2165, -.2325, -.1740, -.1401, -.1320, -.1113, -.1234, -.0929, -.1584, -.2303, -.4716, -.5886]
CM_UP = [.1750, .1584, .1590, .1216, .1409, .1580, .1845, .2087, .2152, .1978, .2022, .1814, .1478, .0922, .0745, .0713, -.0540, -.2244, -.3389, -.4723]
# Corrections of the simulation: for every tail angle, and for the deep stall
# with the tail nose up, level and nose down.
DCM = [.019] * 6 + [.02, .04, .04, .05] + [.06] * 10
DS_UP = [0] * 12 + [0, .048, .039, 0, .084, .099, .020, 0]
DS_MID = [0] * 12 + [.010, .064, .105, .075, .106, .132, .050, .040]
DS_DOWN = [0] * 12 + [.0254, .0407, .0822, .0583, .0785, .0468, -.0210, -.0378]
# Yaw and roll moment at 10 degrees of sideslip to the right and to the left.
CN_R = [.0141, .0238, .0302, .0398, .0414, .0421, .0427, .0404, .0296, .0258, -.0019, -.0295, -.0440, -.0694, -.0548, -.0258, -.0019, .0059, -.0075, -.0048]
CN_L = [-.0219, -.0248, -.0297, -.0366, -.0413, -.0415, -.0416, -.0375, -.0308, -.0240, .0091, .0396, .0506, .0451, .0254, .0040, -.0061, .0003, .0133, .0051]
CL_R = [-.0171, -.0116, -.0102, -.0186, -.0182, -.0209, -.0322, -.0430, -.0440, -.0403, -.0248, .0011, -.0148, -.0206, -.0222, -.0201, -.0188, -.0220, -.0186, -.0154]
CL_L = [.0234, .0104, .0107, .0183, .0185, .0219, .0328, .0433, .0453, .0400, .0064, .0037, .0050, .0170, .0147, .0176, .0229, .0245, .0208, .0205]
CMQ = [-6.84, -6.84, -6.84, -3.42, -5.48, -5.45, -6.02, -6.70, -5.69, -6.00, -6.20, -6.40, -6.60, -6.00, -5.50, -5.00, -4.50, -3.50, -5.60, -4.04]
CLP = [-.366, -.366, -.366, -.377, -.345, -.434, -.408, -.388, -.329, -.294, -.230, -.210, -.120, -.100, -.100, -.120, -.140, -.100, -.150, -.200]
CLR = [-.155, -.155, -.155, -.201, -.0024, .088, .205, .220, .319, .437, .680, .100, .447, -.330, -.068, .118, .0802, .0529, .0868, -.0183]
CNP = [-.0006, -.0006, -.0006, .0424, -.0075, -.0214, -.0320, -.0320, .050, .150, .130, .158, .240, .150, 0, -.200, -.300, .150, 0, 0]
CNR = [-.517, -.517, -.517, -.461, -.414, -.397, -.373, -.455, -.550, -.582, -.595, -.637, -1.020, -.840, -.541, -.350, -.350, -.070, -.150, -.150]

CD0 = 0.0202
K = 0.135  # k_induced_mach at low speed in aircraft.ron
CL_LEF = 0.22  # cl_lef in aircraft.ron, per radian, added by the simulation


def lef_deg(alpha):
    """Leading-edge flap of the flight computer at low speed."""
    return min(max(1.38 * alpha + 1.45 - 1.0, 0.0), 25.0)


def mixed(down, up, i):
    share = lef_deg(A[i]) / 25.0
    return down[i] if i >= len(up) else down[i] * share + up[i] * (1 - share)


out = {k: [] for k in ("cl", "cd", "cm", "up", "down", "cnb", "clb")}
for i, a in enumerate(A):
    s, c = math.sin(math.radians(a)), math.cos(math.radians(a))
    x, z = mixed(CX, CX_LEF0, i), mixed(CZ, CZ_LEF0, i)
    cl, cd = -z * c + x * s, -x * c - z * s
    out["cl"].append(cl - CL_LEF * math.radians(lef_deg(a)))
    out["cd"].append(max(cd - CD0 - K * cl * cl, 0.0) if a >= 15 else 0.0)
    level = CM[i] + DS_MID[i]
    out["cm"].append(mixed(CM, CM_LEF0, i) + DCM[i] + DS_MID[i])
    out["up"].append(CM_UP[i] + DS_UP[i] - level)
    out["down"].append(CM_DOWN[i] + DS_DOWN[i] - level)
    slope = math.radians(20)
    out["cnb"].append((CN_R[i] - CN_L[i]) / slope)
    out["clb"].append((CL_R[i] - CL_L[i]) / slope)

# Flying backwards was not measured: a flat plate, turned by the tail.
back = {"cl": [(135, -0.85), (180, 0.0)], "cm": [(135, -0.45), (180, 0.0)]}
front = {"cl": [(-180, 0.0), (-135, 0.85), (-90, 0.0), (-45, -1.25)], "cm": [(-180, 0.0), (-90, 0.35), (-45, 0.12)]}
fields = {
    "cl_alpha_deg": out["cl"], "cd_separation_deg": out["cd"], "cm_alpha_deg": out["cm"],
    "cm_tail_up_deg": out["up"], "cm_tail_down_deg": out["down"], "cm_q_deg": CMQ,
    "cl_beta_deg": out["clb"], "cl_p_deg": CLP, "cl_r_deg": CLR,
    "cn_beta_deg": out["cnb"], "cn_p_deg": CNP, "cn_r_deg": CNR,
}
keys = {"cl_alpha_deg": "cl", "cm_alpha_deg": "cm"}
path = "data/aircraft/f16c/aircraft.ron"
text = open(path).read()
for name, ys in fields.items():
    k = keys.get(name)
    rows = front.get(k, []) + list(zip(A, ys)) + back.get(k, [])
    if name == "cd_separation_deg":
        rows = [(0, 0.0), (10, 0.0)] + [r for r in rows if r[0] >= 15] + [(135, 1.0), (180, 0.1)]
    body = "".join(f"            ({float(a)}, {y:.4f}),\n" for a, y in rows)
    text, n = re.subn(rf"( {name}: Table1D\(knots: \[\n).*?(\n? *\]\))", lambda m: m[1] + body + "        ])", text, flags=re.S)
    if n != 1:
        raise SystemExit(f"{name}: found {n} times")
open(path, "w").write(text)
