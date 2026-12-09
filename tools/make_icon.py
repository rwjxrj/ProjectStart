"""生成 assets/app.svg（细节版）、assets/app-small.svg（小尺寸简化版）、app.png 与分级 app.ico。

底板用 n=4 超椭圆（squircle，60% 平滑）的闭合路径，替代 <rect rx>；所有图形都是闭合填充路径。
渲染走本机 Chrome headless（仓库不加渲染依赖），再按尺寸分级写进 ICO：
16/24/32 用简化版，48 以上用细节版。改图标只需调这里再跑一遍：

    python tools/make_icon.py
"""

import math
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
BG = "#171A21"
FG = "#7AD7C7"
SIZE = 1024

# 超椭圆指数：2 是椭圆，越大越方；4 接近 iOS squircle 的观感
N = 4.0


def squircle_path(cx, cy, a, b, n=N, steps=1440):
    pts = []
    for i in range(steps):
        t = 2 * math.pi * i / steps
        ct, st = math.cos(t), math.sin(t)
        x = cx + a * math.copysign(abs(ct) ** (2.0 / n), ct)
        y = cy + b * math.copysign(abs(st) ** (2.0 / n), st)
        pts.append((x, y))
    d = "M " + " L ".join(f"{x:.1f} {y:.1f}" for x, y in pts) + " Z"
    return d


def rounded_rect_path(x, y, w, h, r):
    k = 0.5522847498 * r
    right, bottom = x + w, y + h
    return (
        f"M {x + r} {y} "
        f"L {right - r} {y} C {right - r + k} {y} {right} {y + r - k} {right} {y + r} "
        f"L {right} {bottom - r} C {right} {bottom - r + k} {right - r + k} {bottom} {right - r} {bottom} "
        f"L {x + r} {bottom} C {x + r - k} {bottom} {x} {bottom - r + k} {x} {bottom - r} "
        f"L {x} {y + r} C {x} {y + r - k} {x + r - k} {y} {x + r} {y} Z"
    )


def page(body):
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" '
        f'width="{SIZE}" height="{SIZE}">\n' + body + "\n</svg>\n"
    )


def detailed_svg():
    plate = squircle_path(512, 512, 512, 512)
    triangle = (
        "M 224 276 Q 224 228 266 252 L 610 454 Q 652 478 610 502 "
        "L 266 704 Q 224 728 224 680 Z"
    )
    chevron = "M 294 378 L 434 478 L 294 578"
    bar = rounded_rect_path(580, 656, 220, 96, 48)
    return page(
        f'  <path d="{plate}" fill="{BG}"/>\n'
        f'  <!-- 播放三角 -->\n  <path d="{triangle}" fill="{FG}"/>\n'
        f'  <!-- 终端提示符 chevron（68px 圆头描边，16px 下由简化版接管） -->\n'
        f'  <path d="{chevron}" fill="none" stroke="{BG}" stroke-width="68" '
        'stroke-linecap="round" stroke-linejoin="round"/>\n'
        f'  <!-- 下划线光标 -->\n  <path d="{bar}" fill="{FG}"/>\n'
    )


def small_svg():
    plate = squircle_path(512, 512, 512, 512)
    # 小尺寸去掉 chevron 挖空，三角放大、留白收紧，避免 16px 糊成一团
    triangle = (
        "M 196 264 Q 196 206 246 236 L 640 456 Q 690 486 640 516 "
        "L 246 736 Q 196 766 196 708 Z"
    )
    bar = rounded_rect_path(612, 716, 200, 92, 46)
    return page(
        f'  <path d="{plate}" fill="{BG}"/>\n'
        f'  <path d="{triangle}" fill="{FG}"/>\n'
        f'  <path d="{bar}" fill="{FG}"/>\n'
    )


def render(svg_path: Path, out_png: Path, px: int):
    html = (
        "<!doctype html><meta charset=utf-8>"
        "<style>html,body{margin:0;background:transparent}"
        f"img{{display:block;width:{px}px;height:{px}px}}</style>"
        f"<img src='{svg_path.as_uri()}'>"
    )
    with tempfile.TemporaryDirectory() as td:
        h = Path(td) / "p.html"
        h.write_text(html, encoding="utf-8")
        subprocess.run(
            [
                CHROME,
                "--headless=new",
                "--disable-gpu",
                "--hide-scrollbars",
                "--default-background-color=00000000",
                f"--screenshot={out_png}",
                f"--window-size={px},{px}",
                h.as_uri(),
            ],
            check=True,
            capture_output=True,
        )
    return Image.open(out_png).convert("RGBA")


def main():
    ASSETS.mkdir(exist_ok=True)
    (ASSETS / "app.svg").write_text(detailed_svg(), encoding="utf-8")
    (ASSETS / "app-small.svg").write_text(small_svg(), encoding="utf-8")

    tmp = Path(tempfile.mkdtemp())
    full = render(ASSETS / "app.svg", tmp / "full.png", 1024)
    small = render(ASSETS / "app-small.svg", tmp / "small.png", 512)

    full.resize((256, 256), Image.LANCZOS).save(ASSETS / "app.png")

    frames = {}
    for s in (48, 64, 128, 256):
        frames[s] = full.resize((s, s), Image.LANCZOS)
    for s in (16, 24, 32):
        frames[s] = small.resize((s, s), Image.LANCZOS)

    base = frames[256]
    rest = [frames[s] for s in (16, 24, 32, 48, 64, 128)]
    base.save(
        ASSETS / "app.ico",
        format="ICO",
        sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)],
        append_images=rest,
    )

    print("wrote app.svg app-small.svg app.png app.ico")
    for s in (256, 128, 64, 48, 32, 24, 16):
        frames[s].save(tmp / f"preview-{s}.png")
    print("previews:", tmp)


if __name__ == "__main__":
    sys.exit(main())