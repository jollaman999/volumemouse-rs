#!/usr/bin/env python3
"""Draws docs/demo.gif, the README's illustration: the wheel over a window
scrolls the window, the wheel over the taskbar changes the volume and shows
the OSD. A drawing, not a screen recording; the OSD follows src/win/osd.rs
(sizes, colours, 1.2 s on screen) and the speaker src/icon.rs.

usage: python3 scripts/demo_gif.py [OUT]   (default docs/demo.gif)
Needs Pillow and the Noto Sans font (fonts-noto-core on Debian and Ubuntu).
"""

import math
import sys

from PIL import Image, ImageDraw, ImageFont

W, H = 720, 300          # output size
S = 2                    # drawn at twice the size, then scaled down
FPS = 25
BAR = 48                 # taskbar height
FONT_DIR = "/usr/share/fonts/truetype/noto/"


def font(size, bold=False):
    for name in (["NotoSans-SemiBold.ttf", "NotoSans-Bold.ttf"] if bold else ["NotoSans-Regular.ttf"]):
        try:
            return ImageFont.truetype(FONT_DIR + name, size * S)
        except OSError:
            pass
    return ImageFont.load_default(size * S)


def speaker_covers(u, v):
    """The speaker of src/icon.rs: a box, a cone and two waves."""
    dy = abs(v - 0.5)
    if 0.08 <= u < 0.28 and dy <= 0.14:
        return True
    if 0.28 <= u < 0.52 and dy <= 0.14 + (u - 0.28) / 0.24 * 0.24:
        return True
    dx, dy = u - 0.44, v - 0.5
    if dx <= 0 or abs(dy) > dx * 1.1:
        return False
    d = math.hypot(dx, dy)
    return abs(d - 0.24) <= 0.045 or abs(d - 0.42) <= 0.045


def speaker(size, rgb):
    img = Image.new("RGBA", (size, size))
    px = img.load()
    n = 4
    for y in range(size):
        for x in range(size):
            hit = sum(
                speaker_covers((x + (i + 0.5) / n) / size, (y + (j + 0.5) / n) / size)
                for i in range(n) for j in range(n)
            )
            px[x, y] = (*rgb, round(hit / (n * n) * 255))
    return img


def ease(t):
    t = min(max(t, 0.0), 1.0)
    return t * t * (3 - 2 * t)


# Timeline, in seconds.
NOTCH = 0.2
WINDOW_SCROLL = [0.3 + i * NOTCH for i in range(3)]          # wheel down over the window
MOVE = (1.1, 1.9)                                              # cursor to the taskbar
UP = [2.1 + i * NOTCH for i in range(9)]                       # wheel up over the taskbar
DOWN = [4.4 + i * NOTCH for i in range(4)]                     # wheel down over the taskbar
SHOW = 1.2                                                     # OSD time after the last change
END = DOWN[-1] + SHOW + 0.9
START_VOLUME, STEP = 40, 2
WINDOW_AT = (250, 140)
TASKBAR_AT = (470, H - BAR // 2)


def state(t):
    """Cursor, window scroll, volume, OSD shown, wheel direction at time t."""
    if t < MOVE[0]:
        cur = WINDOW_AT
    else:
        k = ease((t - MOVE[0]) / (MOVE[1] - MOVE[0]))
        cur = (WINDOW_AT[0] + (TASKBAR_AT[0] - WINDOW_AT[0]) * k,
               WINDOW_AT[1] + (TASKBAR_AT[1] - WINDOW_AT[1]) * k)
    scroll = sum(1 for s in WINDOW_SCROLL if t >= s)
    ups = sum(1 for s in UP if t >= s)
    downs = sum(1 for s in DOWN if t >= s)
    volume = START_VOLUME + STEP * (ups - downs)
    changes = [s for s in UP + DOWN if s <= t]
    osd = bool(changes) and t - changes[-1] < SHOW
    wheel = 0
    for s in WINDOW_SCROLL + DOWN:
        if 0 <= t - s < 0.15:
            wheel = -1
    for s in UP:
        if 0 <= t - s < 0.15:
            wheel = 1
    return cur, scroll, volume, osd, wheel


def rect(d, box, fill, r=0):
    x0, y0, x1, y1 = (v * S for v in box)
    if r:
        d.rounded_rectangle((x0, y0, x1, y1), r * S, fill=fill)
    else:
        d.rectangle((x0, y0, x1, y1), fill=fill)


def background():
    img = Image.new("RGB", (W * S, H * S))
    d = ImageDraw.Draw(img)
    for y in range(H * S):
        k = y / (H * S)
        d.line([(0, y), (W * S, y)], fill=(int(70 + 60 * k), int(110 + 40 * k), int(170 + 30 * k)))
    # Taskbar: app buttons in the middle, the notification area at the right.
    rect(d, (0, H - BAR, W, H), (32, 32, 32))
    rect(d, (0, H - BAR, W, H - BAR + 1), (60, 60, 60))
    colors = [(0, 120, 212), (232, 170, 40), (60, 170, 90), (200, 70, 70), (130, 90, 200)]
    x = W // 2 - len(colors) * 20
    for c in colors:
        rect(d, (x + 8, H - BAR + 12, x + 32, H - 12), c, r=5)
        x += 40
    icon = speaker(16 * S, (255, 255, 255))
    img.paste(icon, ((W - 112) * S, (H - BAR // 2 - 8) * S), icon)
    d.text(((W - 64) * S, (H - BAR // 2) * S), "10:24", font=font(12), fill=(255, 255, 255), anchor="lm")
    return img


def window(d, scroll):
    box = (40, 26, 440, 222)
    rect(d, (box[0] + 3, box[1] + 4, box[2] + 3, box[3] + 4), (40, 60, 100), r=8)
    rect(d, box, (250, 250, 250), r=8)
    rect(d, (box[0], box[1], box[2], box[1] + 30), (235, 235, 238), r=8)
    rect(d, (box[0], box[1] + 22, box[2], box[1] + 30), (235, 235, 238))
    top = box[1] + 44
    y = top - scroll * 22
    i = 0
    while y < box[3] - 14:
        if y >= top - 4:
            width = 300 - (i * 47) % 120
            rect(d, (box[0] + 24, y, box[0] + 24 + width, y + 8), (205, 208, 214), r=4)
        y += 22
        i += 1


OSD_W, OSD_H, PAD, ICON, GAP, TEXT, TRACK, RADIUS, MARGIN = 240, 44, 14, 20, 12, 44, 4, 8, 8


def osd(img, d, x, volume):
    y = H - BAR - MARGIN - OSD_H
    rect(d, (x, y, x + OSD_W, y + OSD_H), (32, 32, 32), r=RADIUS)
    mid = y + OSD_H // 2
    icon = speaker(ICON * S, (255, 255, 255))
    img.paste(icon, ((x + PAD) * S, (mid - ICON // 2) * S), icon)
    left = x + PAD + ICON + GAP
    right = x + OSD_W - PAD - TEXT - GAP
    rect(d, (left, mid - TRACK // 2, right, mid + TRACK // 2), (80, 80, 80))
    rect(d, (left, mid - TRACK // 2, left + (right - left) * volume // 100, mid + TRACK // 2), (0, 120, 212))
    d.text(((x + OSD_W - PAD) * S, mid * S), f"{volume}%", font=font(15, bold=True),
           fill=(255, 255, 255), anchor="rm")


def cursor(d, x, y):
    pts = [(0, 0), (0, 17), (4, 13), (7, 20), (10, 19), (7, 12), (12, 12)]
    d.polygon([((x + px) * S, (y + py) * S) for px, py in pts], fill=(255, 255, 255),
              outline=(0, 0, 0), width=S)


def wheel_badge(d, x, y, direction):
    bx, by = x + 16, y + 2
    rect(d, (bx - 1, by - 1, bx + 19, by + 19), (255, 255, 255), r=10)
    rect(d, (bx, by, bx + 18, by + 18), (40, 40, 40), r=9)
    cx, cy = (bx + 9) * S, (by + 9) * S
    k = 5 * S
    tri = [(cx - k, cy + k // 2), (cx + k, cy + k // 2), (cx, cy - k)] if direction > 0 else \
          [(cx - k, cy - k // 2), (cx + k, cy - k // 2), (cx, cy + k)]
    d.polygon(tri, fill=(255, 255, 255))


def frames():
    base = background()
    osd_x = None
    for i in range(int(END * FPS)):
        t = i / FPS
        cur, scroll, volume, shown, wheel = state(t)
        img = base.copy()
        d = ImageDraw.Draw(img)
        window(d, scroll)
        if shown:
            # Placed when it appears, then kept still while it stays up.
            if osd_x is None:
                osd_x = int(min(max(cur[0] - OSD_W / 2, 0), W - OSD_W))
            osd(img, d, osd_x, volume)
        else:
            osd_x = None
        cursor(d, cur[0], cur[1])
        if wheel:
            wheel_badge(d, cur[0], cur[1], wheel)
        yield img.resize((W, H), Image.LANCZOS)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "docs/demo.gif"
    imgs = list(frames())
    # One palette for every frame, from frames spread over the film, so
    # colours do not shift from frame to frame.
    picks = imgs[:: max(1, len(imgs) // 8)]
    sample = Image.new("RGB", (W, H * len(picks)))
    for k, im in enumerate(picks):
        sample.paste(im, (0, k * H))
    palette = sample.quantize(colors=160, method=Image.Quantize.MEDIANCUT)
    gif = [im.quantize(palette=palette, dither=Image.Dither.NONE) for im in imgs]
    gif[0].save(out, save_all=True, append_images=gif[1:], duration=1000 // FPS, loop=0,
                optimize=True, disposal=1)
    print(f"{out}: {len(gif)} frames, {W}x{H}")


if __name__ == "__main__":
    main()
