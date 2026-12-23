"""SVG path data in the few commands the game reads."""

from fontTools.pens.basePen import BasePen


class PathPen(BasePen):
    """Collects absolute path data."""

    def __init__(self):
        super().__init__(None)
        self.parts = []

    def add(self, command, *points):
        self.parts.append(command + " ".join(f"{v:.3f}" for p in points for v in p))

    def _moveTo(self, p):
        self.add("M", p)

    def _lineTo(self, p):
        self.add("L", p)

    def _curveToOne(self, a, b, c):
        self.add("C", a, b, c)

    def _closePath(self):
        self.parts.append("Z")

    def _endPath(self):
        pass

    def data(self):
        return "".join(self.parts)
