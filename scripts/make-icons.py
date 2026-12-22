"""Draw the LinkForge icon and write every file that the apps use.

The mark is a PC screen and a phone, drawn as two links of a chain. Run it from
the repository root after a change: python scripts/make-icons.py (needs Pillow).
"""
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
TOP, BOTTOM = (0x4A, 0x8C, 0xFF), (0x16, 0x48, 0xB8)
PHONE, SCREEN = (0xFF, 0xFF, 0xFF), (0xA8, 0xCB, 0xFF)

# Centre lines in a 1024 unit square: left, top, right, bottom, corner radius.
SCREEN_BOX = (180, 222, 694, 562, 66)
PHONE_BOX = (540, 312, 844, 802, 80)
# (line width, gap where one link passes under the other, scale of the mark)
NORMAL, SMALL = (66, 22, 1.0), (92, 26, 1.06)


def crossings(style):
    """Boxes to cut: the phone under the screen edge, and the other way round."""
    width, gap, _ = style
    half, edge = width / 2 + gap, width / 2 + 2
    screen_right, phone_top = SCREEN_BOX[2], PHONE_BOX[1]
    phone_left, screen_bottom = PHONE_BOX[0], SCREEN_BOX[3]
    return (
        (screen_right - half, phone_top - edge, screen_right + half, phone_top + edge),
        (phone_left - half, screen_bottom - edge, phone_left + half, screen_bottom + edge),
    )


def marks(size, style):
    """Coverage masks of the screen and the phone, `size` pixels wide."""
    over = 8 if size <= 256 else 3
    width, _, scale = style
    unit = size * over / 1024 * scale
    shift = size * over * (1 - scale) / 2

    def put(value):
        return value * unit + shift

    def ring(box, hole):
        mask = Image.new("L", (size * over, size * over))
        draw = ImageDraw.Draw(mask)
        left, top, right, bottom, radius = box
        for grow, shade in ((width / 2, 255), (-width / 2, 0)):
            draw.rounded_rectangle(
                [put(left - grow), put(top - grow), put(right + grow), put(bottom + grow)],
                (radius + grow) * unit,
                fill=shade,
            )
        draw.rectangle([put(value) for value in hole], fill=0)
        return mask.resize((size, size), Image.Resampling.BOX)

    under_screen, under_phone = crossings(style)
    return ring(SCREEN_BOX, under_phone), ring(PHONE_BOX, under_screen)


def icon(size):
    over = 8 if size <= 256 else 3
    big = size * over
    plate = Image.new("L", (big, big))
    inset = 0 if size <= 48 else big * 0.04
    ImageDraw.Draw(plate).rounded_rectangle(
        [inset, inset, big - 1 - inset, big - 1 - inset], (big - 2 * inset) * 0.23, fill=255
    )
    plate = plate.resize((size, size), Image.Resampling.BOX)
    shade = Image.linear_gradient("L").resize((size, size))
    picture = Image.composite(
        Image.new("RGB", (size, size), BOTTOM), Image.new("RGB", (size, size), TOP), shade
    )
    screen, phone = marks(size, SMALL if size <= 32 else NORMAL)
    picture.paste(SCREEN, mask=screen)
    picture.paste(PHONE, mask=phone)
    picture.putalpha(plate)
    return picture


def vector(size_dp, viewport, scale, colors, style):
    """The mark as an Android vector. Each link is cut where it goes under."""
    width = style[0]
    move = (viewport - 1024 * scale) / 2

    def n(value):
        return f"{value:.2f}".rstrip("0").rstrip(".")

    def x(value):
        return n(value * scale + move)

    def ring(box):
        left, top, right, bottom, r = box
        arc = f"a{n(r * scale)},{n(r * scale)} 0,0 1"
        d = n(r * scale)
        return (
            f"M{x(left + r)},{x(top)}H{x(right - r)}{arc} {d},{d}V{x(bottom - r)}"
            f"{arc} -{d},{d}H{x(left + r)}{arc} -{d},-{d}V{x(top + r)}{arc} {d},-{d}z"
        )

    def clip(hole):
        left, top, right, bottom = (x(value) for value in hole)
        full = n(viewport)
        return f"M0,0H{full}V{full}H0zM{left},{top}V{bottom}H{right}V{top}z"

    under_screen, under_phone = crossings(style)
    groups = "".join(
        f"""    <group>
        <clip-path android:pathData="{clip(hole)}" />
        <path
            android:pathData="{ring(box)}"
            android:strokeColor="{color}"
            android:strokeWidth="{n(width * scale)}" />
    </group>
"""
        for box, hole, color in (
            (SCREEN_BOX, under_phone, colors[0]),
            (PHONE_BOX, under_screen, colors[1]),
        )
    )
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Written by scripts/make-icons.py -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="{size_dp}dp"
    android:height="{size_dp}dp"
    android:viewportWidth="{n(viewport)}"
    android:viewportHeight="{n(viewport)}">
{groups}</vector>
"""


def color(rgb):
    return "#%02X%02X%02X" % rgb


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def main():
    desktop = ROOT / "apps/desktop/src-tauri/icons"
    icon(512).save(desktop / "icon.png")
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    pictures = [icon(size) for size in sizes]
    pictures[-1].save(
        desktop / "icon.ico", sizes=[(s, s) for s in sizes], append_images=pictures[:-1]
    )
    # The Linux packages and a macOS bundle take these.
    for name, size in (("32x32", 32), ("128x128", 128), ("128x128@2x", 256)):
        icon(size).save(desktop / f"{name}.png")
    icon(1024).save(desktop / "icon.icns")
    # The mirror window takes raw RGBA, so it needs no image decoder.
    (ROOT / "crates/video-player/src/icon-64.rgba").write_bytes(icon(64).tobytes())

    res = ROOT / "android/app/src/main/res"
    # Launchers show the middle 72 of 108 dp, and only 66 are safe in a circle.
    fit = 74 / 1024
    write(res / "drawable/ic_launcher_foreground.xml",
          vector(108, 108, fit, (color(SCREEN), color(PHONE)), NORMAL))
    write(res / "drawable/ic_launcher_monochrome.xml",
          vector(108, 108, fit, ("#FFFFFF", "#FFFFFF"), NORMAL))
    write(res / "drawable/ic_notification.xml",
          vector(24, 240, 300 / 1024, ("#FFFFFF", "#FFFFFF"), SMALL))
    write(res / "drawable/ic_launcher_background.xml", f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Written by scripts/make-icons.py -->
<shape xmlns:android="http://schemas.android.com/apk/res/android">
    <gradient
        android:angle="270"
        android:endColor="{color(BOTTOM)}"
        android:startColor="{color(TOP)}" />
</shape>
""")
    write(res / "mipmap-anydpi/ic_launcher.xml", """<?xml version="1.0" encoding="utf-8"?>
<!-- Written by scripts/make-icons.py -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@drawable/ic_launcher_background" />
    <foreground android:drawable="@drawable/ic_launcher_foreground" />
    <monochrome android:drawable="@drawable/ic_launcher_monochrome" />
</adaptive-icon>
""")


def preview(path):
    sheet = Image.new("RGB", (900, 560), (32, 32, 32))
    ImageDraw.Draw(sheet).rectangle([450, 0, 900, 560], fill=(243, 243, 243))
    for base in (0, 450):
        big = icon(360)
        sheet.paste(big, (base + 45, 20), big)
        left = base + 30
        for size in (128, 64, 48, 32, 24, 16):
            small = icon(size)
            sheet.paste(small, (left, 410), small)
            left += size + 14
    sheet.save(path)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--preview":
        preview(sys.argv[2])
    else:
        main()
