import json
import os
import re
import sys
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LANGS = {
    "en": ("English", "nplurals=2; plural=(n != 1);"),
    "uk": ("Ukrainian", "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);"),
    "pl": ("Polish", "nplurals=3; plural=(n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);"),
}
STR = r'"((?:[^"\\]|\\.)*)"'


def unesc(s):
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), s)


def esc(s):
    return s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")


def drop_tests(text):
    while True:
        i = text.find("#[cfg(test)]")
        if i < 0:
            return text
        j = text.find("{", i)
        if j < 0:
            return text[:i]
        depth, k = 0, j
        while k < len(text):
            if text[k] == "{":
                depth += 1
            elif text[k] == "}":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        text = text[:i] + text[k + 1:]


def collect():
    seen, out = set(), []

    def add(key, forms, where):
        if key not in seen:
            seen.add(key)
            out.append((key, forms, where))

    for d, ext in (("ui", ".slint"), ("src", ".rs")):
        for name in sorted(os.listdir(os.path.join(ROOT, d))):
            if not name.endswith(ext):
                continue
            text = open(os.path.join(ROOT, d, name), encoding="utf-8").read()
            if ext == ".rs":
                text = drop_tests(text)
            text = "\n".join(l for l in text.split("\n") if not l.lstrip().startswith("//"))
            for m in re.finditer(r"@tr\(\s*" + STR, text) if ext == ".slint" else []:
                add(unesc(m.group(1)), None, f"{d}/{name}")
            if ext == ".rs":
                for m in re.finditer(r"\btr!\(\s*" + STR, text):
                    add(unesc(m.group(1)), None, f"{d}/{name}")
                for m in re.finditer(r"\btrn(?:_with)?\([^\"]*?" + STR + r"\s*,\s*" + STR + r"\s*,\s*" + STR + r"\s*\)", text):
                    forms = [unesc(m.group(i)) for i in (1, 2, 3)]
                    add(forms[0], forms, f"{d}/{name}")
    return out


def norm_ph(s):
    return re.sub(r"\{[0-9a-zA-Z_]*\}|%[a-zA-Z_]+%", "{}", s)


def spotify():
    path = os.path.join(os.environ.get("APPDATA", ""), "Spotify", "Apps", "xpui.spa")
    if not os.path.exists(path):
        print("Spotify не найден, переводы только из own.json")
        return {}, {}
    z = zipfile.ZipFile(path)
    data = {l: json.loads(z.read(f"i18n/{l}.json")) for l in ["ru", *LANGS]}
    single, plural = {}, {}
    for key, v in data["ru"].items():
        if isinstance(v, str):
            single.setdefault(norm_ph(v), key)
        elif isinstance(v, dict) and {"one", "few", "many"} <= v.keys():
            plural.setdefault(tuple(norm_ph(v[k]) for k in ("one", "few", "many")), key)
    return data, (single, plural)


def main():
    items = collect()
    own_path = os.path.join(ROOT, "tools", "i18n", "own.json")
    own = json.load(open(own_path, encoding="utf-8")) if os.path.exists(own_path) else {}
    data, maps = spotify()
    single, plural = maps if maps else ({}, {})
    po = {l: [] for l in LANGS}
    missing = {}
    stats = {"spotify": 0, "own": 0, "missing": 0}
    for key, forms, where in items:
        src_key = None
        if forms is None and norm_ph(key) in single:
            src_key = single[norm_ph(key)]
        elif forms is not None and tuple(norm_ph(f) for f in forms) in plural:
            src_key = plural[tuple(norm_ph(f) for f in forms)]
        any_missing = False
        for l in LANGS:
            val = None
            note = None
            if key in own and l in own[key]:
                val, note = own[key][l], "own"
            elif src_key and l in data and src_key in data[l]:
                v = data[l][src_key]
                if forms is None and isinstance(v, str):
                    val = norm_ph(v)
                elif forms is not None and isinstance(v, dict):
                    order = ["one", "other"] if l == "en" else ["one", "few", "many"]
                    val = [norm_ph(v.get(k, v.get("other", ""))) for k in order]
                note = f"spotify: {src_key}"
            if val is None:
                any_missing = True
            po[l].append((key, forms, where, val, note))
        if src_key:
            stats["spotify"] += 1
        elif any_missing:
            stats["missing"] += 1
            missing[key] = {"forms": forms, "where": where}
        else:
            stats["own"] += 1
    for l, (name, pf) in LANGS.items():
        d = os.path.join(ROOT, "translations", l, "LC_MESSAGES")
        os.makedirs(d, exist_ok=True)
        lines = [
            f"# Hyperion: {name}. Собирает tools/i18n.py, руками не править: свои переводы в tools/i18n/own.json.",
            'msgid ""',
            'msgstr ""',
            f'"Language: {l}\\n"',
            '"MIME-Version: 1.0\\n"',
            '"Content-Type: text/plain; charset=UTF-8\\n"',
            '"Content-Transfer-Encoding: 8bit\\n"',
            f'"Plural-Forms: {pf}\\n"',
            "",
        ]
        for key, forms, where, val, note in po[l]:
            if note:
                lines.append(f"#. {note}")
            lines.append(f"#: {where}")
            lines.append(f'msgid "{esc(key)}"')
            if forms is None:
                lines.append(f'msgstr "{esc(val or "")}"')
            else:
                lines.append(f'msgid_plural "{esc(forms[2])}"')
                vals = val if isinstance(val, list) else []
                n = 2 if l == "en" else 3
                for i in range(n):
                    lines.append(f'msgstr[{i}] "{esc(vals[i] if i < len(vals) else "")}"')
            lines.append("")
        open(os.path.join(d, "hyperion.po"), "w", encoding="utf-8", newline="\n").write("\n".join(lines))
    os.makedirs(os.path.dirname(own_path), exist_ok=True)
    json.dump(missing, open(os.path.join(ROOT, "tools", "i18n", "missing.json"), "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    print(f"текстов {len(items)}: у Spotify {stats['spotify']}, свои {stats['own']}, без перевода {stats['missing']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
