"""Build deterministic multilingual ITN replay with source-level holdout exclusion."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import random
import unicodedata
from zipfile import ZipFile

from build_dataset import spoken


DIGITS = {
    "zh": tuple("零一二三四五六七八九"),
    "en": tuple("zero one two three four five six seven eight nine".split()),
    "de": tuple("null eins zwei drei vier fünf sechs sieben acht neun".split()),
}
NUMBERS = {
    "zh": {n: spoken(n) for n in range(1, 100)},
    "en": dict(enumerate("ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty".split(), 10)),
    "de": dict(enumerate("zehn elf zwölf dreizehn vierzehn fünfzehn sechzehn siebzehn achtzehn neunzehn zwanzig".split(), 10)),
}
FRAMES = {
    "zh": [
        "{}", "库房标签写的是{}，别改后面的说明。", "请复述{}再确认一遍。",
        "登记表里填{}，其余项目留空。", "我说的是{}，不是旁边那一项。",
        "她问这次要不要选{}？", "备注：{}，沿用原来的拼写。",
        "就用{}吧，我已经对过了。", "我的意思是{}。", "旧单上找得到{}吗？",
        "文件里写明{}，再发给我。", "这条先记成{}，回头核对。",
    ],
    "en": [
        "{}", "Please enter {} in the same field.", "The label says {}.", "We can use {} next time.",
        "Do you still have {}?", "Write {} and leave the date as it is.", "Use {} in the test.",
        "I meant {}, yes.", "The second entry is {}.", "Confirm {} before you continue.",
        "Did she say {} or the one we saw yesterday?", "Keep the note beside {}.",
    ],
    "de": [
        "{}", "Bitte {} auf dem Etikett eintragen.", "Hier steht {}.", "Meinst du wirklich {}?",
        "Wir testen morgen {}.", "Schreib {} in die Liste.", "Ich habe {} gesagt.",
        "Die zweite Zeile ist {}.", "Wir vergleichen erst {}.", "Ich würde {} behalten.",
        "Ist für heute {} vorgesehen?", "Der Eintrag {} steht weiter oben.",
    ],
}
VERSION_CUES = {
    "zh": ("版本", "版本号是", "软件版本 ", "固件版本为", "系统版本：", "版本v"),
    "en": ("version ", "Version: ", "release ", "software version ", "version v", "firmware version: "),
    "de": ("Version ", "Softwareversion ", "Version: ", "Firmwareversion ", "Version v", "Versionsnummer: "),
}


def source_key(text):
    return "".join(unicodedata.normalize("NFKC", text).casefold().split())


def spell(text, lang):
    return ("" if lang == "zh" else " ").join(DIGITS[lang][int(c)] for c in text)


def product(rng, lang):
    number = rng.randint(6, 20)
    reading = rng.choice([str(number), NUMBERS[lang].get(number, spell(str(number), lang))])
    choice = rng.randrange(7)
    gap = rng.choice(("", " "))
    if choice < 3:
        brand = rng.choice(("iphone", "IPHONE", "iPhone"))
        badge, model = rng.choice((
            ("叉", "X"), ("x", "X"), ("x s", "XS"), ("叉 S", "XS"), ("x r", "XR"),
        ))
        if choice == 0:
            return brand + gap + badge, "iPhone " + model
        suffix, title = rng.choice((
            ("pro", "Pro"), ("pro max", "Pro Max"), ("mini", "mini"), ("plus", "Plus"),
        ))
        return brand + gap + reading + gap + suffix, f"iPhone {number} {title}"
    if choice == 3:
        return "ipad" + gap + "air" + gap + reading, f"iPad Air {number}"
    if choice == 4:
        return "pixel" + gap + reading + gap + "pro", f"Pixel {number} Pro"
    if choice == 5:
        return "galaxy" + gap + "s" + gap + reading + gap + "ultra", f"Galaxy S{number} Ultra"
    n = rng.randint(1, 5)
    return "macbook air" + gap + "m" + gap + spell(str(n), lang), f"MacBook Air M{n}"


def version(rng, lang):
    parts = [str(rng.randrange(1, 8)), str(rng.randrange(0, 26))]
    if rng.random() < 0.75:
        parts.append(str(rng.randrange(0, 30)))
    if rng.random() < 0.12:
        parts.append(str(rng.randrange(0, 50)))
    if rng.random() < 0.24:
        at = rng.randrange(1, len(parts))
        parts[at] = parts[at].zfill(rng.choice((2, 3)))
    reading = [
        rng.choice((p, spell(p, lang), NUMBERS[lang].get(int(p), spell(p, lang)) if not p.startswith("0") else spell(p, lang)))
        for p in parts
    ]
    separator = rng.choice({
        "zh": ("点", ".", " 点 "),
        "en": (" point ", " dot ", "."),
        "de": (" Punkt ", " punkt ", "."),
    }[lang])
    note = rng.choice(("", "", "r", "-r", "-rc", "-beta", "-alpha"))
    rev = str(rng.randrange(1, 9)) if note else ""
    source = separator.join(reading) + note + (spell(rev, lang) if rev else "")
    target = ".".join(parts) + note + rev
    prefix = rng.choice(VERSION_CUES[lang])
    return prefix + source, prefix + target


def new_rows(seed=20261129):
    rng = random.Random(seed)
    unique = {}

    def store(category, body):
        key = source_key(body[0])
        item = dict(source=body[0], target=body[1], category=category)
        prior = unique.get(key)
        if prior is None:
            unique[key] = item
        return prior is None

    for lang, frames in FRAMES.items():
        for family, generate in (("product", product), ("version", version)):
            added = 0
            while added < 480:
                frame = rng.choice(frames)
                source, target = generate(rng, lang)
                if source != target and store(f"{family}_{lang}", (frame.format(source), frame.format(target))):
                    added += 1

    for n in range(600):
        lang = rng.choice(tuple(FRAMES))
        frame = rng.choice(FRAMES[lang])
        a = rng.randint(10, 99)
        b = rng.randint(0, 9)
        stable = rng.choice((
            f"https://example.invalid/releases/iphone{a}pro-v1.{b}.0-rc2.exe",
            f"`iphone{a}pro`", f"`release_{a}_{b}`", f"iphone{a}pro.apk",
            f"build_{a}.{b}.rc2", f"firmware-v{a}.{b}.0.zip", f"1.{a}.{b}.0-rc2",
            "iPhone XS", "iPhone 19 Pro", "We are still on the old version", "版本特性看文档",
        ))
        text = frame.format(stable)
        store("protected", (text, text))
        first_src, first_tgt = product(rng, lang)
        other_src, other_tgt = version(rng, lang)
        join = rng.choice(("，", " / ", " | ", "、", " und ", " + "))
        store("mixed", (frame.format(first_src + join + other_src), frame.format(first_tgt + join + other_tgt)))
        if n % 4 == 0:
            # Missing separators are common between contiguous ASR entity spans.
            src = rng.choice(("iphone叉", "iphone x s", "iphone xr"))
            normalized = {"iphone叉": "iPhone X", "iphone x s": "iPhone XS", "iphone xr": "iPhone XR"}[src]
            body = rng.choice(FRAMES["zh"])
            store("mixed", (body.format(src + "iphone" + str(a) + "pro"),
                            body.format(normalized + f" iPhone {a} Pro")))

    return list(unique.values())


def rescue_rows(seed=20261130):
    rng = random.Random(seed)
    unique = {}
    frames = (
        "我在检测表上读到{}，先核对标签。", "盖章之前请确认{}是否清楚。",
        "第二份运单只标了{}。", "维修记录里提到了{}，等配件到了再处理。",
        "她让我把{}写在蓝色那栏。", "包装盒旁的纸条上写了{}。",
        "Before inspection, check the label for {}.", "The inventory tab shows {} in the left column.",
        "At the counter they called it {}.", "Save {} in the device field.",
        "Vor der Prüfung steht {} auf dem Zettel.", "Im zweiten Feld steht {}, so habe ich es gehört.",
        "Der Techniker hat {} aufgeschrieben.", "Für diese Zeile brauche ich {}."
    )

    def add(category, frame, source, target):
        source, target = frame.format(source), frame.format(target)
        key = source_key(source)
        if key in unique and unique[key]["target"] != target:
            raise ValueError(f"conflicting rescue label for {source!r}")
        unique[key] = dict(source=source, target=target, category=category)

    phonetic = (
        ("叉", "X"), ("艾克斯", "X"), ("艾克斯艾斯", "XS"), ("叉艾斯", "XS"),
        ("X S", "XS"), ("叉 R", "XR"), ("x r", "XR"),
    )
    for frame in frames:
        for alias in ("爱疯", "iPhone", "IPHONE"):
            for source, target in phonetic:
                gap = rng.choice(("", " "))
                add("spoken_alias", frame, alias + gap + source, f"iPhone {target}")
        for n in rng.sample(range(6, 21), 8):
            suffix, title = rng.choice((("pro", "Pro"), ("pro max", "Pro Max"), ("plus", "Plus")))
            add("spoken_alias", frame, f"爱疯{spoken(n)}{suffix}", f"iPhone {n} {title}")

    specs = {
        "USB": (" ", ("1.0", "2.0", "3.0", "3.1", "3.2", "4")),
        "HDMI": (" ", ("1.4", "2.0", "2.1", "2.2")),
        "TLS": (" ", ("1.0", "1.1", "1.2", "1.3")),
        "Python": (" ", tuple(f"3.{n}" for n in range(8, 15))),
        "Windows": (" ", ("7", "8", "8.1", "10", "11")),
        "Wi-Fi": (" ", ("4", "5", "6", "7")),
        "UTF": ("-", ("8", "16", "32")),
        "IPv": ("", ("4", "6")),
        "SHA": ("-", ("1", "224", "256", "384", "512")),
        "RS": ("-", ("232", "422", "485")),
    }
    for name, (gap, values) in specs.items():
        for value in values:
            for lang, separator in (("zh", "点"), ("en", " point "), ("de", " Punkt ")):
                digits = value.split(".")
                phrase = separator.join(NUMBERS[lang].get(int(part), spell(part, lang)) for part in digits)
                for frame in rng.sample(frames, 3):
                    reading = rng.choice((name, " ".join(name))) if name in ("USB", "UTF") else name
                    add("technical", frame, reading + " " + phrase, name + gap + value)

    keep = (
        "爱疯", "艾克斯艾斯", "第一反应", "第一次见面", "投进一粒球", "看了一眼", "买了一束新鲜的花",
        "那部叫《三体》的书", "稍稍差一点", "地点很远", "拉开一点距离", "前面还有一段话",
        "三三两两地走出门", "一举一动", "毫不意外", "A  B  C", "X S", "Pro   Max", "iphone",
        "iPhone XS", "iPhone 19 Pro", "The windows ten yards away are open", "move pixel one to the right",
        "Version control saves the old text", "Die alten Fenster bleiben offen", "in einer Reihe",
        "0.0700", "0010-0007", "1.08.04r2",
    )
    for literal in keep:
        for frame in rng.sample(frames, 8):
            add("identity_contrast", frame, literal, literal)
    for n in range(6, 59):
        for literal in (f"config.iphone{n}pro.enabled", f"iphone{n}pro.rs",
                        f"https://example.invalid/iphone{n}pro/version-001.2"):
            add("identity_contrast", rng.choice(frames), literal, literal)
    for name in ("X S", "Pro  Max", "A  B", "UTF 八", "Q  R", "A   B   C"):
        for description in ("包含两个空格", "中间有两个空格", "不要改空格", "引号里面是原文"):
            sentence = f"示例写作“{name}”，{description}。"
            add("identity_contrast", "{}", sentence, sentence)

    for month in range(1, 13):
        for day in rng.sample(range(1, 25), 8):
            one = f"{spoken(month)}月{spoken(day)}"
            written = f"{month}月{day}"
            event = rng.choice(("日验收。", "号不是还有备件吗？", "日约了核对名册。", "号那天我再过去。"))
            frame = rng.choice(("计划上记的是{}", "她后来解释说{}", "请确认去的是{}"))
            add("mixed", frame, one + event, written + event)
    for n in range(2, 31):
        elapsed = rng.choice(("等了", "不超过", "必须至少停留", "还要过", "已经待了"))
        add("mixed", rng.choice(frames), f"{elapsed}{spoken(n)}分钟", f"{elapsed}{n}分钟")
        total = n * 100
        noun = rng.choice(("多位来宾", "多人", "多本书", "多张票"))
        add("mixed", rng.choice(frames), f"现场有{spoken(total)}{noun}", f"现场有{total}{noun}")
    return list(unique.values())


def rows(data):
    return [json.loads(line) for line in data.decode("utf-8-sig").splitlines() if line.strip()]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--prior", type=Path, required=True)
    parser.add_argument("--exclude", nargs="+", type=Path, required=True)
    parser.add_argument("--supplement", action="store_true")
    args = parser.parse_args()
    excluded = set()
    for path in args.exclude:
        if path.suffix == ".jsonl":
            for row in rows(path.read_bytes()):
                excluded.update(source_key(row[key]) for key in ("source", "target", "canonical_reference",
                                                                 "original_reference") if isinstance(row.get(key), str))
        else:
            fixture = json.loads(path.read_bytes())
            for row in fixture:
                for direction in (1, 2):
                    excluded.add(source_key("".join(s if isinstance(s, str) else s[direction]
                                                    for s in row["segments"])))
    with ZipFile(args.prior) as prior:
        old = rows(prior.read("candidate-data/train.jsonl"))
    rng = random.Random(401084)
    result = {}
    fresh = new_rows()
    if args.supplement:
        fresh = rng.sample(fresh, 1900) + rescue_rows()
    for row in fresh:
        key = source_key(row["source"])
        if key not in excluded:
            result[key] = row
    counts = Counter(row["category"] for row in result.values())
    rng.shuffle(old)
    for row in old:
        key = source_key(row["source"])
        if key in excluded or key in result:
            continue
        result[key] = row | {"category": "replay_" + row["category"]}
        if len(result) >= sum(counts.values()) + (2900 if args.supplement else 4600):
            break
    assert result.keys().isdisjoint(excluded)
    combined = list(result.values())
    rng.shuffle(combined)
    data = "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in combined).encode("utf-8")
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "train.jsonl").write_bytes(data)
    print(json.dumps({"rows": len(combined), "new": dict(counts), "excluded_keys": len(excluded),
                      "author": "deterministic local generation", "sha256": hashlib.sha256(data).hexdigest()}))


if __name__ == "__main__":
    main()
