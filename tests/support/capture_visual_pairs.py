"""Capture 2-up normal and thumbnail-size comparisons with Chromium."""

import argparse
import os
from html import escape
import subprocess
from pathlib import Path


def document(board, label, files, directory):
    cards = "\n".join(
        f'<article><h2>{version}</h2><img src="{escape(os.path.relpath(image, directory), quote=True)}" alt="{label}"></article>'
        for version, image in files
    )
    return f"""<!doctype html><meta charset="utf-8"><style>
* {{ box-sizing: border-box }}
body {{ margin:0; padding:18px; background:#e9edf0; color:#182533; font:14px system-ui }}
h1 {{ font-size:17px; margin:0 0 10px }}
h2 {{ font-size:12px; margin:0 0 6px }}
main {{ display:grid; grid-template-columns:repeat({len(files)}, minmax(0, 1fr)); gap:14px; height:calc(100vh - 72px) }}
article {{ display:flex; flex-direction:column; min-width:0; min-height:0 }}
img {{ display:block; width:100%; min-height:0; height:0; flex:1; object-fit:contain;
       object-position:center; background:#f6f8f9 }}
</style><h1>{board} · {label}</h1><main>{cards}</main>"""


def capture(root, chromium):
    output = root / "comparisons"
    output.mkdir(exist_ok=True)
    links = []
    boards = [("usb-uart", 2), ("led", 2), ("hub", 20), ("hub-replacement", 1),
              ("dense", 1), ("double-sided", 1), ("profile", 1)]
    for board, revision in boards:
        for label, name in [
            ("schematic", f"schematic-r{revision}.svg"),
            ("PCB preview", f"board-r{revision}.png"),
            ("assembled", "assembled.png"),
            ("underside", "assembled-bottom.png"),
        ]:
            files = [(build.capitalize(), root / build / board / name) for build in ("before", "after")]
            if not all(path.exists() for _, path in files):
                continue
            key = f"{board}-{label.lower().replace(' ', '-')}"
            variants = [(key, files)]
            if board == "hub" and label == "schematic":
                relayout = root / "after/hub-relayout/schematic-r21.svg"
                if relayout.exists():
                    variants.append((f"{key}-relayout", [files[1], ("Relayout", relayout)]))
            if board == "led" and label == "assembled":
                underside = files[1][1].with_name("assembled-bottom.png")
                if underside.exists():
                    variants.append((f"{key}-sides", [("Top", files[1][1]), ("Bottom", underside)]))
            for stem, pair in variants:
                html = output / f"{stem}.html"
                html.write_text(document(board, label, pair, output), encoding="utf-8")
                if chromium is None:
                    links.append(f'<li><a href="{stem}.html">{board} · {label}</a></li>')
                    continue
                links.append(
                    f'<li>{stem} · <a href="{stem}-normal.png">normal</a> · '
                    f'<a href="{stem}-thumbnail.png">thumbnail</a> · '
                    f'<a href="{stem}.html">full-size sources</a></li>'
                )
                for scale, size in [("normal", "1640,700"), ("thumbnail", "672,272")]:
                    screenshot = output / f"{stem}-{scale}.png"
                    subprocess.run([
                        chromium, "--headless=new", "--disable-gpu", "--no-first-run",
                        f"--user-data-dir={output / 'chromium-profile'}",
                        f"--window-size={size}", "--hide-scrollbars",
                        "--virtual-time-budget=1000", f"--screenshot={screenshot}", html.as_uri(),
                    ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    (output / "index.html").write_text(
        '<!doctype html><meta charset="utf-8"><title>Etchline render comparisons</title>'
        '<h1>Etchline render comparisons</h1><ul>' + "\n".join(links) + "</ul>",
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    parser.add_argument("chromium", nargs="?", help="optional Chromium executable for screenshots")
    args = parser.parse_args()
    capture(args.directory.resolve(), args.chromium)
