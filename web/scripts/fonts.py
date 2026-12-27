#!/usr/bin/env python3
"""Make the two Chinese fonts in src/fonts, each with only the characters the pages set in it.

waft-serif.woff2 is Noto Serif SC, for the headings. The package splits that font into about a
hundred files by how common a character is, and the few in use are spread over ten of them, some
700 KB. This puts them into one variable font of about a tenth of that.

waft-kai.woff2 is LXGW WenKai, for the letter. Whole it is over 8 MB, so the site does not depend
on it: this script fetches the package from npm, unless it is given the font file.

Run it after changing a Chinese heading or the letter:

    pip install fonttools brotli
    python3 scripts/fonts.py [lxgw-wenkai-extra-500-normal.woff2]

A character that is missing still shows: the page then falls back to another font.
"""

import re
import subprocess
import sys
import tarfile
import tempfile
from html import unescape
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

WEB = Path(__file__).resolve().parent.parent
OUT = WEB / "src/fonts"
SERIF_PACKAGE = WEB / "node_modules/@fontsource-variable/noto-serif-sc"
KAI_PACKAGE = "@fontsource/lxgw-wenkai@6.0.0"
KAI_FILE = "package/files/lxgw-wenkai-extra-500-normal.woff2"

# What the style sheets set in the serif: headings and a few short labels.
SERIF = [
    r"<h[123]\b[^>]*>(.*?)</h[123]>",
    r'<(?:span|p)\b[^>]*class="(?:os|ticket-lead)\b[^"]*"[^>]*>(.*?)</(?:span|p)>',
    r"<dt\b[^>]*>(.*?)</dt>",
    r"<b\b[^>]*>(.*?)</b>",
]
# The letter, down to the slip at its foot.
KAI = [r'<article class="letter"(.*?)<p class="letter-ps"']
# Punctuation that any later heading or letter is likely to need.
MARKS = "，。、：；？！（）《》"
QUOTES = "“”‘’—…·"


def wanted(patterns: list[str], always: str) -> set[str]:
    found = set(always)
    for page in ("index.html", "privacy.html"):
        html = (WEB / page).read_text("utf8")
        for pattern in patterns:
            for match in re.finditer(pattern, html, re.S):
                text = unescape(re.sub(r"<[^>]*>", "", match.group(1)))
                found.update(ch for ch in text if ord(ch) > 0x2000)
    return found


def serif_files() -> list[tuple[Path, set[int]]]:
    """The package's files, each with the characters it is for."""
    css = (SERIF_PACKAGE / "wght.css").read_text("utf8")
    out = []
    for face in re.findall(r"@font-face\s*{(.*?)}", css, re.S):
        path = re.search(r"url\(\.?/?([^)]+?\.woff2)\)", face).group(1)
        codes: set[int] = set()
        for part in re.search(r"unicode-range:\s*([^;]+)", face).group(1).split(","):
            first, _, last = part.strip()[2:].partition("-")
            codes.update(range(int(first, 16), int(last or first, 16) + 1))
        out.append((SERIF_PACKAGE / path, codes))
    return out


def cut(path: Path, codes: set[int]) -> TTFont:
    options = subset.Options()
    options.layout_features = []
    options.hinting = False
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.drop_tables += ["GSUB", "GPOS", "GDEF", "BASE", "HVAR", "VVAR", "VORG", "vhea", "vmtx", "DSIG"]
    font = TTFont(path)
    cutter = subset.Subsetter(options)
    cutter.populate(unicodes=codes)
    cutter.subset(font)
    return font


def join(fonts: list[TTFont]) -> TTFont:
    """All glyphs in the first font. The files are cut from one font, so their axes agree."""
    base = fonts[0]
    if len(fonts) == 1:
        return base
    order = list(base.getGlyphOrder())
    cmap = dict(base.getBestCmap())
    glyf, hmtx, gvar = base["glyf"], base["hmtx"], base["gvar"]
    for n, font in enumerate(fonts[1:], 1):
        name = {old: f"f{n}.{old}" for old in font.getGlyphOrder() if old != ".notdef"}
        for old, new in name.items():
            glyph = font["glyf"][old]
            if glyph.isComposite():
                for part in glyph.components:
                    part.glyphName = name[part.glyphName]
            glyf.glyphs[new] = glyph
            hmtx.metrics[new] = font["hmtx"].metrics[old]
            gvar.variations[new] = font["gvar"].variations.get(old, [])
            order.append(new)
        cmap.update({code: name[old] for code, old in font.getBestCmap().items()})
    base.setGlyphOrder(order)
    glyf.glyphOrder = order
    for table in base["cmap"].tables:
        table.cmap = {code: name for code, name in cmap.items() if code < 0x10000 or table.format == 12}
    base["maxp"].numGlyphs = len(order)
    return base


def write(family: str, letters: set[str], files: list[tuple[Path, set[int]]]) -> None:
    fonts, missing = [], {ord(ch) for ch in letters}
    for path, codes in files:
        here = missing & codes
        if here:
            fonts.append(cut(path, here))
            missing -= here
    if missing:
        sys.exit(f"not in {family}: " + "".join(map(chr, sorted(missing))))
    font = join(fonts)
    # Safari draws every weight as the thinnest one when a variable font has no full set of names.
    own = {1: family, 3: f"{family} web subset", 4: family, 6: family.replace(" ", "") + "-Regular", 16: family}
    for record in font["name"].names:
        if record.nameID in own:
            record.string = own[record.nameID]
    path = OUT / f"{family.lower().replace(' ', '-')}.woff2"
    font.flavor = "woff2"
    font.save(path)
    print(f"{path.name}: {len(letters)} characters from {len(fonts)} files, {path.stat().st_size / 1024:.0f} KB")


def fetch_kai(folder: Path) -> Path:
    subprocess.run(["npm", "pack", KAI_PACKAGE, "--silent"], cwd=folder, check=True, stdout=subprocess.DEVNULL)
    kai = folder / "kai.woff2"
    with tarfile.open(next(folder.glob("*.tgz"))) as pack:
        kai.write_bytes(pack.extractfile(KAI_FILE).read())
    return kai


def main() -> None:
    OUT.mkdir(exist_ok=True)
    write("Waft Serif", wanted(SERIF, MARKS + QUOTES), serif_files())
    with tempfile.TemporaryDirectory() as tmp:
        kai = Path(sys.argv[1]) if len(sys.argv) > 1 else fetch_kai(Path(tmp))
        write("Waft Kai", wanted(KAI, MARKS), [(kai, set(TTFont(kai).getBestCmap()))])


if __name__ == "__main__":
    main()
