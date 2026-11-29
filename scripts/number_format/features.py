"""Character features shared by the baseline and the routed model."""

from functools import lru_cache
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEST = HERE.parents[1] / "src-tauri/src/services/number_format"
CUES = [s.split() for s in (DEST / "cues.txt").read_text(encoding="utf-8").splitlines() if s]
EXTRA = [s.split() for s in (DEST / "context_cues.txt").read_text(encoding="utf-8").splitlines() if s]
WINDOW = 14
BREAKS = "，,。！？!?；;\r\n、：:《》“”\u201c\u201d"
SCALE = 16


def context(text, left):
    zone = text[-WINDOW:] if left else text[:WINDOW]
    for i, c in enumerate(reversed(zone) if left else zone):
        if c in BREAKS:
            if i == 0:
                return ""
            zone = zone[-i:] if left else zone[:i]
            break
    return zone.lower().strip(" \t") if zone.isascii() else "".join(
        c.lower() if c.isascii() else c for c in zone
    ).strip(" \t")


def ascii_word(c):
    return c.isascii() and c.isalnum()


def matches(word, text, left):
    if left:
        return text.endswith(word) and (
            not ascii_word(word[0]) or len(text) == len(word) or not ascii_word(text[-len(word)-1])
        )
    return text.startswith(word) and (
        not ascii_word(word[-1]) or len(text) == len(word) or not ascii_word(text[len(word)])
    )


def hashed(kind, slot, value):
    h = (2166136261 ^ (kind * 128 + slot)) * 16777619 & 0xffffffff
    for c in value:
        h = (h ^ ord(c)) * 16777619 & 0xffffffff
    return h ^ (h >> 16)


def group(clock, span):
    if not clock:
        return 0
    minute = span.split("点", 1)[1][:-1]
    # Bare single digits can denote tenths of a score or measured quantity.
    return 2 if len(minute) > 1 or minute == "十" else 1


@lru_cache(maxsize=32768)
def legacy_features(group_id, left, right):
    clock = group_id != 0
    result = []
    def add(slot, value=""):
        result.append(hashed(clock, slot, value))

    add(0)
    for side, zone in enumerate((left[::-1], right)):
        for size in range(1, min(4, len(zone)) + 1):
            add(1 + side, zone[:size])
        # Unpositioned nearby bigrams learn lexical evidence such as 扣分.
        for i in range(min(len(zone) - 1, 7)):
            add(3 + side, zone[i:i+2])
        if not zone:
            add(5 + side)
        elif ascii_word(zone[0]):
            add(7 + side)
    if clock:
        score = any(word in left for word in CUES[4])
        unit = any(right.startswith(word) for word in CUES[5])
        timing = any(word in left or word in right for word in CUES[6])
        mask = int(score) | int(unit) << 1 | int(timing) << 2
    else:
        brand = any(matches(w, left, True) for words in CUES[:2] for w in words)
        edition = any(matches(w, right, False) for words in CUES[2:4] for w in words)
        quantity = any(right.startswith(word) for word in CUES[7])
        mask = int(brand) | int(edition) << 1 | int(quantity) << 2
    # Each strong evidence category and its combination get learned coefficients.
    for i in range(3):
        if mask & (1 << i):
            add(9 + i)
    add(12 + mask)
    if clock:
        add(20 + group_id)
    return result


@lru_cache(maxsize=65536)
def routed_features(group_id, left, right):
    """Dense semantic slots followed by hashed lexical residuals within each head."""
    clock = group_id != 0
    if clock:
        event = CUES[6] + EXTRA[2] + EXTRA[3]
        flags = [
            any(w in left for w in CUES[4] + EXTRA[10]) or any(left.endswith(w) for w in EXTRA[5]),
            any(w in right for w in EXTRA[1]),
            any(right.startswith(w) for w in CUES[5]),
            any(w in left for w in event + EXTRA[11]) or any(left.endswith(w) for w in EXTRA[6]),
            any(w in right for w in event),
        ]
    else:
        flags = [
            any(matches(w, left, True) for words in CUES[:2] for w in words),
            any(matches(w, right, False) for words in CUES[2:4] for w in words),
            any(right.startswith(w) for w in CUES[7]),
            any(w in left for w in EXTRA[0]),
            any(w in right for w in EXTRA[4]),
        ]
    mask = sum(int(v) << i for i, v in enumerate(flags))
    shape = int(group_id == 2)
    semantic = [0, 1 + mask, 33 + 32 * shape + mask, 106 + shape]
    semantic.extend(97 + i for i, v in enumerate(flags) if v)
    support = (flags[3] or flags[4]) if clock else (flags[0] or flags[1] or flags[3] or flags[4])
    contrary = (flags[0] or flags[1] or flags[2]) if clock else flags[2]
    semantic.append(108 + shape * 4 + int(support) * 2 + int(contrary))
    if clock and any(left.endswith(w) for w in EXTRA[6]):
        semantic.append(116 + shape)
    if clock and any(w in right for w in EXTRA[2]):
        semantic.append(118 + shape)
    if clock and any(right.startswith(w) for w in CUES[6] + EXTRA[2]):
        semantic.append(120 + shape)
    if clock and any(left.endswith(w) for w in EXTRA[5]):
        semantic.append(122 + shape)
    if not clock:
        direct = any(left.endswith(w) for w in EXTRA[7])
        noun = right[1:] if right.startswith(("型", "号", "代", "款")) else right
        device = any(noun.startswith(w) for w in EXTRA[8])
        counter = flags[2] or any(right.startswith(w) for w in EXTRA[9]) or left.endswith("第")
        if direct:
            semantic.append(124)
        if device:
            semantic.append(125)
        if counter:
            semantic.append(126)
    lexical = []
    for side, zone in enumerate((left[::-1], right)):
        if not zone:
            semantic.append(102 + side)
        elif ascii_word(zone[0]):
            semantic.append(104 + side)
        for size in range(1, min(4, len(zone)) + 1):
            lexical.append(hashed(0, 1 + side, zone[:size]))
        for size in (1, 2, 3):
            for i in range(min(8, len(zone) - size + 1)):
                lexical.append(hashed(0, 8 + side * 3 + size, zone[i:i + size]))
    return semantic, lexical


@lru_cache(maxsize=32768)
def clock_evidence(left, right):
    risk = any(w in left or w in right for w in EXTRA[14]) or "评" in right
    after = right
    for adverb in ("准时", "正式", "统一", "再", "就", "将", "要", "才"):
        if after.startswith(adverb):
            after = after[len(adverb):]
            break
    strong = any(left.endswith(w) for w in EXTRA[12]) or any(after.startswith(w) for w in EXTRA[13])
    for link in ("时间为", "时间是", "改在", "定在", "推迟到", "在", "是", "于"):
        if left.endswith(link):
            stem = left[:-len(link)]
            strong |= any(stem.endswith(w) for w in EXTRA[13] + EXTRA[2])
            break
    return strong, risk


def eligible(g, left, right, span):
    semantic, _ = routed_features(g, left, right)
    mask = semantic[1] - 1
    if g == 0:
        return 126 not in semantic and (bool(mask & 3) or 124 in semantic or 125 in semantic)
    shape = int(g == 2)
    if mask & 6 or 122 + shape in semantic:
        return False
    if mask & 1 and 116 + shape not in semantic and 120 + shape not in semantic:
        return False
    return g == 2 or bool(mask & 24) or (not left and not right)
