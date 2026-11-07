#!/usr/bin/env python3
"""Makes crates/ui/assets/walkers/: each insect avatar walking in place,
for the `Loading` component.

Each leg is wrapped in a group that swings it about its hip (SMIL, which
runs inside an `<img>`), three legs at a time like a real insect: front
and back on one side with the middle on the other. The ones drawn without
legs (butterflies, the moth, the dragonfly) flap instead.

LEGS lists each insect's legs, front to back, as (left shapes, left hip,
right shapes, right hip[, swing]): shapes are indexes into the SVG's drawn shapes in
document order (path, polygon, rect, ...), hips are in its viewBox units.

Run from the repo root: python3 build/walkers/rig.py
"""

import re
from pathlib import Path

SRC = Path("crates/ui/assets/avatars")
OUT = Path("crates/ui/assets/walkers")

# One step: a leg's swing forward and back.
STEP = "0.9s"
# How far a leg swings either way, in degrees.
SWING = 12
# Room around the insect, as a share of its size, for legs swinging out
# past where the drawing ends.
PAD = 0.08
# The body's sway with each step, in degrees.
SWAY = 2.5
EASE = 'calcMode="spline" keyTimes="0;0.5;1" keySplines=".45 0 .55 1;.45 0 .55 1"'

LEGS = {
    "ant": [
        ([7, 12], (164.91, 73.6), [4, 11], (166.59, 73.6)),
        ([8, 13], (164.87, 78.13), [5, 10], (166.63, 78.13)),
        ([9, 14], (165.41, 80.02), [6, 15], (166.09, 80.02)),
    ],
    "bee": [
        ([6, 1], (262.41, 262.58), [9, 4], (281.22, 262.58)),
        ([7, 2], (268.01, 271.43), [10, 5], (275.63, 271.43)),
        ([8, 0], (266.98, 276.63), [12, 3], (276.65, 276.63)),
    ],
    "chafer-beetle": [
        ([2, 3], (155.57, 359.83), [0, 1], (175.93, 359.83)),
        ([4, 5], (153.54, 370.49), [8, 9], (177.96, 370.49)),
        ([6, 7], (150.42, 385.64), [10, 11], (181.08, 385.64)),
    ],
    "fly": [
        ([2, 15], (65.08, 372.59), [13, 12], (82.11, 372.59)),
        ([3, 1], (70.47, 383.03), [14, 11], (76.71, 383.02)),
        ([4, 0], (69.23, 385.98), [6, 5], (77.99, 385.98)),
    ],
    "grasshopper": [
        ([8, 9], (377.28, 60.09), [4, 5], (391.73, 60.09)),
        ([7, 6], (374.17, 72.4), [3, 2], (394.84, 72.4)),
        # The big hind legs lie along the body: a small swing.
        ([10, 11, 12], (374.1, 80.94), [22, 23, 25], (394.91, 80.94), 4),
    ],
    "ladybug": [
        ([4], (62.56, 190.68), [1], (84.66, 190.68)),
        ([3], (61.43, 201.6), [0], (85.8, 201.6)),
        ([5], (65.53, 212.95), [2], (81.7, 212.95)),
    ],
    "longhorn-beetle": [
        ([4, 5], (378.26, 263.73), [10, 11], (390.74, 263.73)),
        ([6, 7], (379.14, 268.32), [12, 15], (389.87, 268.32)),
        ([8, 9], (375.95, 290.91), [16, 17], (393.05, 290.91)),
    ],
    "rhinoceros-beetle": [
        ([1, 9], (261.35, 170.19), [0, 23], (282.31, 170.19)),
        ([12, 10], (261.64, 177.86), [16, 14], (282.02, 177.86)),
        ([11, 13], (260.76, 192.46), [15, 17], (282.9, 192.46)),
    ],
    "stag-beetle": [
        ([10, 11], (59.79, 69.11), [5, 6], (87.43, 69.11)),
        ([12, 13], (66.53, 86.07), [7, 8], (80.69, 86.07)),
        ([0, 1], (60.62, 102.21), [2, 3], (86.6, 102.21)),
    ],
    "wasp": [
        ([7, 1], (374.33, 368.0), [27, 4], (394.68, 368.0)),
        ([8, 2], (379.88, 378.74), [28, 5], (389.13, 378.74)),
        ([20, 0], (376.16, 385.04), [40, 3], (392.84, 385.04)),
    ],
    "weevil": [
        ([8, 9], (160.13, 275.16), [14, 15], (171.37, 275.16)),
        ([10, 11], (158.56, 281.56), [16, 17], (172.93, 281.56)),
        ([12, 13], (158.51, 296.59), [18, 19], (172.98, 296.59)),
    ],
}

# Drawn head down: turned to face up, the way the sand under them moves.
TURNED = {"ladybug"}

# Drawn without legs: these flap their wings.
FLAPPERS = ["blue-moth", "dragonfly", "red-butterfly", "swallowtail-butterfly", "yellow-butterfly"]

SHAPE = re.compile(r"<(?:path|polygon|polyline|rect|circle|ellipse|line)\b[^>]*?/>", re.S)


def rotate(a, x, y, dur=STEP):
    """Swings a group from `a` degrees to `-a` and back about (x, y)."""
    vals = f"{a} {x} {y};{-a} {x} {y};{a} {x} {y}"
    return (
        f'<animateTransform attributeName="transform" type="rotate" values="{vals}" '
        f'dur="{dur}" repeatCount="indefinite" {EASE}/>'
    )


def split(svg):
    """(opening <svg> tag, with PAD added to its viewBox; its content; the
    original viewBox's numbers)."""
    head = re.match(r"<svg\b[^>]*>", svg).group(0)
    body = svg[len(head) : svg.rindex("</svg>")]
    vx, vy, vw, vh = [float(n) for n in re.search(r'viewBox="([^"]+)"', head).group(1).split()]
    px, py = vw * PAD, vh * PAD
    padded = f"{vx - px:.2f} {vy - py:.2f} {vw + 2 * px:.2f} {vh + 2 * py:.2f}"
    head = re.sub(r'viewBox="[^"]+"', f'viewBox="{padded}"', head)
    return head, body, (vx, vy, vw, vh)


def walker(name, legs):
    head, body, (vx, vy, vw, vh) = split((SRC / f"{name}.svg").read_text())
    cx, cy = round(vx + vw / 2, 2), round(vy + vh / 2, 2)
    # Which leg each shape belongs to: its hip and which way it swings
    # first. Tripods: left front, right middle, left back together.
    wrap = {}
    for k, (left, lhip, right, rhip, *swing) in enumerate(legs):
        swing = swing[0] if swing else SWING
        first = swing if k % 2 == 0 else -swing
        for i in left:
            wrap[i] = (-first, lhip)  # Left legs swing clockwise to go forward.
        for i in right:
            wrap[i] = (-first, rhip)  # Mirrored, and in the other tripod.
    count = iter(range(10_000))

    def leg(m):
        i = next(count)
        if i not in wrap:
            return m.group(0)
        a, (x, y) = wrap[i]
        return f"<g>{rotate(a, x, y)}{m.group(0)}</g>"

    body = SHAPE.sub(leg, body)
    sway = rotate(SWAY, cx, cy)
    turn = f' transform="rotate(180 {cx} {cy})"' if name in TURNED else ""
    return f"{head}<g{turn}><g>{sway}{body}</g></g></svg>\n"


def flapper(name):
    head, body, (vx, vy, vw, vh) = split((SRC / f"{name}.svg").read_text())
    cx = round(vx + vw / 2, 2)
    # Seen from above, a wingbeat squeezes the wings toward the body.
    flap = (
        f'<animateTransform attributeName="transform" type="scale" values="1 1;0.35 1;1 1" '
        f'dur="0.7s" repeatCount="indefinite" {EASE}/>'
    )
    return f'{head}<g transform="translate({cx} 0)"><g>{flap}<g transform="translate({-cx} 0)">{body}</g></g></g></svg>\n'


def main():
    OUT.mkdir(exist_ok=True)
    for name, legs in LEGS.items():
        (OUT / f"{name}.svg").write_text(walker(name, legs))
    for name in FLAPPERS:
        (OUT / f"{name}.svg").write_text(flapper(name))


if __name__ == "__main__":
    main()
