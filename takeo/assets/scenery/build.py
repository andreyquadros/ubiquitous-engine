"""Turns raw pictures into the landscapes that ship in Takeo, and their thumbnails.

Run: pip install pillow && python3 assets/scenery/build.py <folder of PNG or JPEG files named by slug>

Only the pictures of that folder are written; the others stay as they are.
"""
import io, pathlib, sys
from concurrent.futures import ProcessPoolExecutor
from PIL import Image, ImageCms, ImageOps

HERE = pathlib.Path(__file__).resolve().parent
FULL, THUMB = (3840, 2160), (640, 360)
# The best quality that fits in SIZE. A picture that is mostly sky makes a small file, and skies are where bands
# show, so it gets the highest. A forest passes the size with any of them, and hides what is lost.
QUALITIES, SIZE = (97, 95, 93, 91, 89, 87), 1_000_000


def open_raw(file):
    im = Image.open(file)
    profile = im.info.get("icc_profile")
    im = ImageOps.exif_transpose(im).convert("RGB")
    if profile:
        # Nobody reads the profile after this: without converting, the colours of a wide one come out dull.
        im = ImageCms.profileToProfile(im, ImageCms.ImageCmsProfile(io.BytesIO(profile)), ImageCms.createProfile("sRGB"))
    return im


def build(file):
    raw = open_raw(file)
    # Cut from the middle to 16:9.
    im = ImageOps.fit(raw, FULL, Image.Resampling.LANCZOS)
    for quality in QUALITIES:
        out = io.BytesIO()
        im.save(out, "WEBP", quality=quality, method=6)
        if out.tell() <= SIZE:
            break
    (HERE / f"{file.stem}.webp").write_bytes(out.getvalue())
    (HERE / "thumbs").mkdir(exist_ok=True)
    im.resize(THUMB, Image.Resampling.BOX).save(HERE / "thumbs" / f"{file.stem}.jpg", quality=88, optimize=True)
    enlarged = raw.width < FULL[0] or raw.height < FULL[1]
    return f"{file.stem:18} {out.tell() / 1e6:5.2f} MB, quality {quality}" + (", ENLARGED: the raw picture is too small" if enlarged else "")


if __name__ == "__main__":
    files = sorted(f for f in pathlib.Path(sys.argv[1]).iterdir() if f.suffix.lower() in (".png", ".jpg", ".jpeg"))
    with ProcessPoolExecutor() as pool:
        for line in pool.map(build, files):
            print(line, flush=True)
    print(f"{sum(f.stat().st_size for f in HERE.rglob('*.*') if f.suffix in ('.webp', '.jpg')) / 1e6:.1f} MB in all")
