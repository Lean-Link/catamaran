"""Puts the frames of scripts/record-demo.mjs together: docs/images/demo.gif, with a line under
each picture that says what happens, and docs/images/plan.png, one picture without a line.

    node scripts/record-demo.mjs
    python scripts/demo-gif.py        (needs Pillow: pip install pillow)
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

IMAGES = Path(__file__).resolve().parent.parent / "docs" / "images"
FRAMES = IMAGES / "frames"

# (the frame's name without its number, seconds it stays, the line under it)
STORY = [
    ("start", 2.0, "Catamaran: two file panels, driven from the keyboard"),
    ("plan", 3.6, "An AI assistant proposes a plan. Nothing has changed yet."),
    ("plan-last-step", 1.0, "You read it step by step…"),
    ("step-left-out", 3.0, "…and leave out what you don't want (Space)."),
    ("applying", 0.7, "Enter applies the rest, as one operation."),
    ("applied", 3.0, "Enter applies the rest, as one operation."),
    ("undo-asked", 2.4, "Ctrl+Shift+Z takes the whole plan back."),
    ("undone", 3.4, "Every file is where it was."),
]
STILL = "step-left-out"

YELLOW, BLACK = (0xF5, 0xBC, 0x1E), (0x0D, 0x0D, 0x0D)
STRIP, TEXT_SIZE = 44, 19


def font():
    for name in ("seguisb.ttf", "segoeui.ttf", "DejaVuSans-Bold.ttf", "Arial Bold.ttf"):
        try:
            return ImageFont.truetype(name, TEXT_SIZE)
        except OSError:
            pass
    return ImageFont.load_default(TEXT_SIZE)


def frame(name):
    found = sorted(FRAMES.glob(f"??-{name}.png"))
    if not found:
        raise SystemExit(f"No frame '{name}' in {FRAMES}: run node scripts/record-demo.mjs first")
    return Image.open(found[0]).convert("RGB")


def with_line(picture, text, face):
    out = Image.new("RGB", (picture.width, picture.height + STRIP), YELLOW)
    out.paste(picture, (0, 0))
    draw = ImageDraw.Draw(out)
    width = draw.textlength(text, font=face)
    draw.text(((out.width - width) / 2, picture.height + (STRIP - TEXT_SIZE) / 2 - 3), text, fill=BLACK, font=face)
    return out


def main():
    face = font()
    pictures = [with_line(frame(name), text, face) for name, _, text in STORY]
    # One palette for all frames, so a colour doesn't flicker from one picture to the next.
    sheet = Image.new("RGB", (pictures[0].width, pictures[0].height * len(pictures)))
    for i, p in enumerate(pictures):
        sheet.paste(p, (0, i * p.height))
    palette = sheet.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
    frames = [p.quantize(palette=palette, dither=Image.Dither.NONE) for p in pictures]
    gif = IMAGES / "demo.gif"
    frames[0].save(gif, save_all=True, append_images=frames[1:], duration=[int(s * 1000) for _, s, _ in STORY],
                   loop=0, optimize=False, disposal=1)
    still = IMAGES / "plan.png"
    frame(STILL).save(still, optimize=True)
    for f in (gif, still):
        print(f"{f.relative_to(IMAGES.parent.parent)}  {f.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
