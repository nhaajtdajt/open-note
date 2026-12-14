"""Puts pictures of the C# app and the Rust app side by side: compare.py <C# folder> <Rust folder> <out folder>

Pairs files of the same name. The third picture is the Rust one in gray with every differing pixel in red;
the text output says how much differs and where, so a moved line shows up as rows, antialiasing as dust.
"""
import sys
from pathlib import Path

from PIL import Image, ImageChops

FAINT = 24  # a channel may differ this much (antialiasing)


def flat(file: Path) -> Image.Image:
    picture = Image.open(file).convert("RGBA")  # see-through parts over gray
    return Image.alpha_composite(Image.new("RGBA", picture.size, "gray"), picture).convert("RGB")


def compare(a: Path, b: Path, out: Path) -> str:
    one, two = flat(a), flat(b)
    size = (max(one.width, two.width), max(one.height, two.height))
    same = [Image.new("RGB", size, "magenta") for _ in range(2)]
    same[0].paste(one)
    same[1].paste(two)
    r, g, b_ = ImageChops.difference(*same).split()
    mask = ImageChops.lighter(ImageChops.lighter(r, g), b_).point(lambda v: 255 if v > FAINT else 0)
    marked = same[1].convert("L").convert("RGB")
    marked.paste((255, 0, 0), mask=mask)
    sheet = Image.new("RGB", (size[0] * 3 + 20, size[1]), "white")
    for i, picture in enumerate([*same, marked]):
        sheet.paste(picture, (i * (size[0] + 10), 0))
    sheet.save(out / a.name)
    share = mask.histogram()[255] / (size[0] * size[1])
    sizes = "" if one.size == two.size else f"  SIZE {one.size} -> {two.size}"
    return f"{share:7.2%}  {a.name}{sizes}  differs inside {mask.getbbox()}"


if __name__ == "__main__":
    left, right, out = map(Path, sys.argv[1:4])
    out.mkdir(parents=True, exist_ok=True)
    names = {p.name for p in left.glob("*.png")}
    print("\n".join(sorted((compare(left / n, right / n, out) for n in names if (right / n).exists()), reverse=True)))
    for n in sorted(names ^ {p.name for p in right.glob("*.png")}):
        print("only in one:", n)
