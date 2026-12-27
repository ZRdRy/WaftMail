#!/usr/bin/env python3
"""Keeps the texts of the app in res/values*/strings.xml, together with the iPhone app's translations.

    strings.py adopt         writes the Chinese texts found in the code as resources
    strings.py add <file>    adds texts the iPhone app does not have, from a JSON file:
                             {"中文": {"en": "…", "zh-Hant": "…", "ja": "…", "fr": "…", "es": "…"}}
    strings.py check         says which texts lack a language, and which are not used

While writing a page, put the text itself where it is needed, in Chinese and with the placeholders of
the iPhone app's catalog (`%@`, `%lld`):

    str("收件箱")                    in a composable      -> str(R.string.inbox)
    text("已移到“%@”", name)         anywhere else        -> text(R.string.moved_to, name)
    str("已归档 %lld 封", count)     where a language has -> plural(R.plurals.archived_messages, count, count)
    id("收件箱")                     the resource itself  -> R.string.inbox
    str("word.starred")              a word that other languages have several for, see the iPhone
                                     app's Words.swift    -> str(R.string.word_starred)

`adopt` then puts it into every language, named after its English words. What the iPhone app does
not have is listed, to be translated and handed to `add` first.
"""
import json
import re
import sys
import xml.sax.saxutils as sax
from pathlib import Path

ANDROID = Path(__file__).resolve().parent.parent
RES = ANDROID / "app/src/main/res"
CODE = ANDROID / "app/src"
CATALOGS = [ANDROID.parent / "ios/Resources/Localizable.xcstrings", ANDROID.parent / "ios/Widgets/Localizable.xcstrings"]
FOLDERS = {"en": "values", "zh-Hans": "values-zh", "zh-Hant": "values-b+zh+Hant", "ja": "values-ja", "fr": "values-fr", "es": "values-es"}
# Words of Kotlin and Java, and a text that Compose has under the same name.
RESERVED = set("in_progress abstract assert boolean break byte case catch char class const continue default do double else enum extends final finally float for goto if implements import in instanceof int interface is long native new object package private protected public return short static super switch synchronized this throw throws transient try typealias val var void volatile when while true false null fun".split())
PLACE = re.compile(r"%(?:(\d+)\$)?(lld|ld|d|@|lf|\.\d+lf)|%%")


def android(text):
    """iOS placeholders as Android's, each with its number."""
    count = 0

    def place(match):
        nonlocal count
        if match.group(0) == "%%":
            return "%%"
        count += 1
        kind = {"@": "s", "lld": "d", "ld": "d", "d": "d"}.get(match.group(2), "s")
        return f"%{match.group(1) or count}${kind}"

    return PLACE.sub(place, text)


def forms(entry):
    """One text, or one for each quantity."""
    if "stringUnit" in entry:
        return entry["stringUnit"]["value"]
    plural = entry.get("variations", {}).get("plural")
    if plural:
        return {quantity: form["stringUnit"]["value"] for quantity, form in plural.items()}
    device = entry.get("variations", {}).get("device")
    if device:
        return forms(device.get("iphone") or device.get("other") or next(iter(device.values())))
    return None


def catalog():
    texts = {}
    for path in reversed(CATALOGS):
        for key, entry in json.loads(path.read_text("utf-8"))["strings"].items():
            found = {language: forms(form) for language, form in entry.get("localizations", {}).items()}
            found = {language: form for language, form in found.items() if form}
            found.setdefault("zh-Hans", key)
            texts[key] = found
    return texts


# Reading and writing the resources


def escape(text):
    text = sax.escape(text).replace("\\", "\\\\").replace("'", "\\'").replace('"', '\\"').replace("\n", "\\n")
    if text[:1] in "@?":
        text = "\\" + text
    if text != text.strip() or "  " in text:
        text = f'"{text}"'
    return text


def unescape(text):
    text = sax.unescape(text)
    if len(text) > 1 and text[0] == text[-1] == '"':
        text = text[1:-1]
    return re.sub(r"\\(.)", lambda m: "\n" if m.group(1) == "n" else m.group(1), text, flags=re.S)


def read(language):
    path = RES / FOLDERS[language] / "strings.xml"
    if not path.exists():
        return {}
    source = path.read_text("utf-8")
    texts = {name: unescape(text) for name, text in re.findall(r'<string name="(\w+)">(.*?)</string>', source, re.S)}
    for name, items in re.findall(r'<plurals name="(\w+)">(.*?)</plurals>', source, re.S):
        texts[name] = {quantity: unescape(text) for quantity, text in re.findall(r'<item quantity="(\w+)">(.*?)</item>', items, re.S)}
    return texts


def write(language, texts):
    lines = ["<resources>"]
    for name, text in sorted(texts.items()):
        if isinstance(text, dict):
            lines.append(f'    <plurals name="{name}">')
            lines += [f'        <item quantity="{quantity}">{escape(form)}</item>' for quantity, form in sorted(text.items(), key=lambda x: ["zero", "one", "two", "few", "many", "other"].index(x[0]))]
            lines.append("    </plurals>")
        else:
            lines.append(f'    <string name="{name}">{escape(text)}</string>')
    (RES / FOLDERS[language] / "strings.xml").write_text("\n".join(lines + ["</resources>", ""]), "utf-8")


class Texts:
    def __init__(self):
        self.languages = {language: read(language) for language in FOLDERS}
        self.names = {}
        for name, text in self.languages["zh-Hans"].items():
            self.names.setdefault(name if name.startswith("word_") else self.key(text), name)

    @staticmethod
    def key(text):
        return re.sub(r"%\d\$", "%", text["other"] if isinstance(text, dict) else text)

    def put(self, found, chinese):
        """Adds a text in all its languages and returns its name."""
        if chinese.startswith("word."):
            name = self.word(chinese)
            for language in FOLDERS:
                self.languages[language][name] = android(found.get(language) or found["en"])
            self.names[name] = name
            return name
        key = self.key(android(found["zh-Hans"] if isinstance(found["zh-Hans"], str) else found["zh-Hans"]["other"]))
        if key in self.names:
            return self.names[key]
        is_plural = any(isinstance(form, dict) for form in found.values())
        english = found["en"]["other"] if isinstance(found["en"], dict) else found["en"]
        words = re.sub(r"[^a-z0-9]+", "_", PLACE.sub(" ", english).lower().replace("’", "").replace("'", "")).strip("_").split("_")
        name = "_".join(words[:6])[:44].strip("_") or "text"
        if name in RESERVED or name[0].isdigit():
            name = "text_" + name
        base, number = name, 2
        while name in self.languages["zh-Hans"]:
            name, number = f"{base}_{number}", number + 1
        for language in FOLDERS:
            form = found.get(language) or found["en"]
            if is_plural:
                form = form if isinstance(form, dict) else {"other": form}
                self.languages[language][name] = {quantity: android(text) for quantity, text in form.items()}
            else:
                self.languages[language][name] = android(form)
        self.names[key] = name
        return name

    @staticmethod
    def word(key):
        return "word_" + re.sub(r"([A-Z])", r"_\1", key[5:]).lower()

    def is_plural(self, name):
        return isinstance(self.languages["zh-Hans"][name], dict)

    def save(self):
        for language, texts in self.languages.items():
            write(language, texts)


# The code

CALL = re.compile(r'(?<![\w.])(str|text|id)\(\s*"((?:[^"\\]|\\.)*)"')


def end_of_call(source, at):
    """The place of the bracket that closes the call, and where its arguments are divided."""
    depth, commas, quoted = 0, [], False
    while True:
        char = source[at]
        if quoted:
            if char == "\\":
                at += 1
            elif char == '"':
                quoted = False
        elif char == '"':
            quoted = True
        elif char in "([{":
            depth += 1
        elif char in ")]}":
            if depth == 0:
                return at, commas
            depth -= 1
        elif char == "," and depth == 0:
            commas.append(at)
        at += 1


def adopt():
    known, texts, missing = catalog(), Texts(), {}
    for path in sorted(CODE.rglob("*.kt")):
        source = path.read_text("utf-8")
        at, out = 0, []
        for call in iter(lambda: CALL.search(source, at), None):
            kind, chinese = call.group(1), call.group(2).replace("\\n", "\n").replace('\\"', '"').replace("\\$", "$")
            out.append(source[at:call.start()])
            at = call.end()
            name = texts.names.get(Texts.word(chinese) if chinese.startswith("word.") else Texts.key(android(chinese)))
            if not name and chinese in known and "en" in known[chinese]:
                name = texts.put(known[chinese], chinese)
            if not name:
                missing.setdefault(chinese, path.name)
                out.append(call.group(0))
                continue
            is_plural = texts.is_plural(name)
            end, commas = end_of_call(source, at)
            resource = f"R.{'plurals' if is_plural else 'string'}.{name}"
            if kind == "id":
                out.append(resource)
                at = end + 1
            elif is_plural:
                bounds = commas + [end]
                arguments = [source[a + 1:b].strip() for a, b in zip(bounds, bounds[1:])]
                form = texts.languages["zh-Hans"][name]["other"]
                number = next((int(n) for n in re.findall(r"%(\d)\$d", form)), 1)
                out.append(f"{'plural' if kind == 'str' else 'pluralText'}({resource}, {', '.join([arguments[number - 1]] + arguments)})")
                at = end + 1
            else:
                out.append(f"{kind}({resource}")
        out.append(source[at:])
        changed = "".join(out)
        if changed != source:
            needed = ["app.waftmail.R"] if "R." in changed and "package app.waftmail\n" not in changed else []
            if "package app.waftmail.ui\n" not in changed:
                needed += [f"app.waftmail.ui.{name}" for name in ("plural", "pluralText") if f" {name}(" in changed or f"({name}(" in changed]
            for name in needed:
                if f"import {name}\n" not in changed:
                    changed = re.sub(r"(package [\w.]+\n\n)", rf"\1import {name}\n", changed, count=1)
            path.write_text(changed, "utf-8")
    texts.save()
    if missing:
        print("Not in the iPhone app's catalog:")
        for chinese, file in missing.items():
            print(f"  {file}: {json.dumps(chinese, ensure_ascii=False)}")
    return not missing


def add(path):
    texts = Texts()
    for chinese, found in json.loads(Path(path).read_text("utf-8")).items():
        lacking = [language for language in FOLDERS if language != "zh-Hans" and not found.get(language)]
        if lacking:
            sys.exit(f"{chinese}: no {', '.join(lacking)}")
        found.setdefault("zh-Hans", chinese)
        print(f"{chinese}: {texts.put(found, chinese)}")
    texts.save()


def check():
    texts, is_fine = Texts(), True
    code = "\n".join(path.read_text("utf-8") for path in [*CODE.rglob("*.kt"), *(ANDROID / "app/src/main").rglob("*.xml")] if path.name != "strings.xml")
    chinese = texts.languages["zh-Hans"]
    for language, known in texts.languages.items():
        for name in sorted(chinese.keys() ^ known.keys()):
            is_fine = False
            print(f"{FOLDERS[language]}: {name} is {'missing' if name in chinese else 'not in Chinese'}")
        for name in chinese.keys() & known.keys():
            places = [sorted(re.findall(r"%\d\$[sd]", text["other"] if isinstance(text, dict) else text)) for text in (chinese[name], known[name])]
            if places[0] != places[1]:
                is_fine = False
                print(f"{FOLDERS[language]}: {name} has other values")
    for name in sorted(chinese):
        if not re.search(rf"\b(R\.(string|plurals)\.|@string/|@plurals/){name}\b", code):
            is_fine = False
            print(f"not used: {name}")
    print(f"{len(chinese)} texts in {len(FOLDERS)} languages")
    return is_fine


def prune():
    """Takes away what the code no longer uses."""
    texts = Texts()
    code = "\n".join(path.read_text("utf-8") for path in [*CODE.rglob("*.kt"), *(ANDROID / "app/src/main").rglob("*.xml")] if path.name != "strings.xml")
    for name in list(texts.languages["zh-Hans"]):
        if not re.search(rf"\b(R\.(string|plurals)\.|@string/|@plurals/){name}\b", code):
            for known in texts.languages.values():
                known.pop(name, None)
            print(f"removed {name}")
    texts.save()


if __name__ == "__main__":
    task = sys.argv[1] if len(sys.argv) > 1 else ""
    if task == "adopt":
        sys.exit(0 if adopt() else 1)
    elif task == "add" and len(sys.argv) == 3:
        add(sys.argv[2])
    elif task == "check":
        sys.exit(0 if check() else 1)
    elif task == "prune":
        prune()
    else:
        sys.exit(__doc__)
