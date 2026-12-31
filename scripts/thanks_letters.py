"""The letters of the New Year's message that Montserrat, as the app brings it, does not have: only the signs the message uses, in
every weight from 500 to 800.

    py scripts/thanks_letters.py <folder with the variable fonts of Google Fonts: Montserrat.ttf, NotoSansJP.ttf, NotoSansKR.ttf, NotoSansSC.ttf>

Again whenever the text in crates/orbiters-fireworks/src/messages.rs changes (a test in crates/orbiters-ui/src/letters.rs says so). Needs fontTools."""

import io
import re
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

ROOT = Path(__file__).resolve().parent.parent
FACES = ROOT / "crates/orbiters-ui/assets/faces"
WANTED = {"ru": ("Montserrat", "Montserrat-Cyrillic"), "ja": ("NotoSansJP", "NotoSansJP"), "ko": ("NotoSansKR", "NotoSansKR"), "zh-Hans": ("NotoSansSC", "NotoSansSC")}

source = (ROOT / "crates/orbiters-fireworks/src/messages.rs").read_text(encoding="utf-8")
has = TTFont(FACES / "Montserrat/Montserrat.ttf").getBestCmap()
for tag, (family, name) in WANTED.items():
    line = re.search(rf'^\s*"{tag}" => (.*)$', source, re.M)[1]
    text = "".join(re.findall(r'"([^"]*)"', re.sub(r"\\u\{\w+\}", "", line)))
    signs = sorted({ord(c) for c in text if not c.isspace()} - set(has))
    font = instancer.instantiateVariableFont(TTFont(Path(sys.argv[1]) / f"{family}.ttf"), {"wght": (500, 600, 800)})
    # (Read again: a sign that is the same in every weight has no variations then, and the subsetter wants none.)
    whole = io.BytesIO()
    font.save(whole)
    font = TTFont(whole)
    options = subset.Options(layout_features=[], hinting=False, name_IDs=[0, 1, 2, 5, 6, 13, 14], notdef_outline=True)
    small = subset.Subsetter(options)
    small.populate(unicodes=signs)
    small.subset(font)
    out = FACES / family / f"{name}.ttf"
    out.parent.mkdir(exist_ok=True)
    font.save(out)
    print(tag, len(signs), "signs", out.stat().st_size, "bytes", out.relative_to(ROOT))
