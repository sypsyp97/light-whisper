"""Validate a complete offline ITN proposal against the original transcript."""

import re

from build_dataset import DIGITS, clock_target, spoken
from lexicon import BRANDS, IDIOMS, PERIODS, SCORE_CUES


_ZH_DIGIT = dict(zip(DIGITS, "0123456789"))
_ZH_DIGIT.update({"〇": "0", "两": "2"})
_DIGIT_CHARS = "[0-9零〇一二两三四五六七八九]"
_NUM_CHARS = "[0-9零〇一二两三四五六七八九十百千万亿]"
_NUMBER = _NUM_CHARS + "+"
_PERIOD_KIND = dict(PERIODS)
_PERIOD = "|".join(sorted(_PERIOD_KIND, key=len, reverse=True))
_DAY = {"今早": "今天", "今晚": "今天", "明早": "明天", "明晚": "明天", "昨晚": "昨天"}
_SCORE_PREFIXES = tuple(SCORE_CUES)
_MINUTE = rf"(?:半|整|一刻|{_NUMBER}分(?!钟|之))"
_ENDPOINT = rf"{_NUMBER}点(?:{_MINUTE})?(?!{_NUM_CHARS})"
_CLOCK = rf"(?:{_PERIOD})?{_ENDPOINT}"
_JOIN = "[到至–—－~～-]"
_BRAND = "|".join(map(re.escape, sorted(BRANDS, key=len, reverse=True)))
_FIXED = "|".join(map(re.escape, sorted(
    {*IDIOMS, "一直", "一起", "一边", "一遍", "一方面", "一两", "大一", "大二", "大三", "大四"},
    key=len, reverse=True,
)))
_DECIMAL = rf"{_NUMBER}(?:\.点|点|\.){_DIGIT_CHARS}+"
_SUFFIX = rf"(?:毫升|升|的平方|的立方|[ ]?(?:XXXL|XXL|XXS|XL|XS)(?![A-Za-z]))"
_SOURCE_SUFFIX = rf"(?:{_SUFFIX}|(?:乘以|除以)(?={_NUMBER}))"
_SPAN = re.compile(
    rf"(?P<range>{_CLOCK}{_JOIN}{_CLOCK})|"
    rf"(?P<qq>QQ(?:号码|号){_NUMBER})|"
    rf"(?P<badge>(?:{_BRAND})叉{_DIGIT_CHARS}(?!{_NUM_CHARS}))|"
    rf"(?P<homophone>举马过河)|"
    rf"(?P<fixed>{_FIXED})|"
    rf"(?P<clock>{_CLOCK})|"
    rf"(?P<quantity>(?:百分之)?(?:{_DECIMAL}|{_NUMBER})(?:{_SOURCE_SUFFIX})?)"
)
_CLOCK_PARTS = re.compile(
    rf"(?P<period>{_PERIOD})?(?P<hour>{_NUMBER})点(?P<minute>{_MINUTE})?"
)
_QUANTITY_PARTS = re.compile(
    rf"(?P<percent>百分之)?(?P<number>{_DECIMAL}|{_NUMBER})(?P<suffix>{_SUFFIX}|乘以|除以)?"
)
_FACTORS = {"亿": 10**8, "万": 10**4, "千": 1000, "百": 100, "十": 10}
_SUFFIX_TEXT = {"毫升": "ml", "升": "L", "的平方": "²", "的立方": "³", "乘以": "×", "除以": "÷"}


def _digit_text(text):
    return "".join(_ZH_DIGIT.get(c, c) for c in text)


def _integer(text, *, serial=False):
    digits = _digit_text(text)
    if digits.isascii() and digits.isdigit():
        # A bare two-glyph sequence like 三四 generally denotes an approximation.
        if len(text) == 2 and all(c in _ZH_DIGIT for c in text) and digits[0] != "0" and not serial:
            return None
        return digits

    if len(text) > 24:
        return None

    def read(part):
        part = part.lstrip("零")
        if not part:
            return 0
        if len(part) == 1 and part in _ZH_DIGIT:
            return int(_ZH_DIGIT[part])
        for unit, factor in _FACTORS.items():
            if unit in part:
                head, tail = part.split(unit, 1)
                return (read(head) if head else 1) * factor + read(tail)
        raise ValueError("invalid cardinal")

    normalized = text.replace("〇", "零").replace("两", "二")
    try:
        value = read(normalized)
    except ValueError:
        return None
    return str(value) if spoken(value) == normalized else None


def _quantity(text):
    parts = _QUANTITY_PARTS.fullmatch(text)
    number_parts = re.split(r"\.点|点|\.", parts["number"], maxsplit=1)
    integer = _integer(number_parts[0])
    if integer is None:
        return ()
    if len(number_parts) == 2:
        integer = f"{integer}.{_digit_text(number_parts[1])}"
    suffix = parts["suffix"] or ""
    written_suffix = _SUFFIX_TEXT.get(suffix, suffix.lstrip(" "))
    if parts["percent"]:
        return (integer + "%",) if not suffix else ()
    return integer + suffix, integer + written_suffix


def _clock(text):
    parts = _CLOCK_PARTS.fullmatch(text)
    hour = _integer(parts["hour"])
    if hour is None or len(hour) > 2 or int(hour) > 23:
        return None
    minute_text = parts["minute"]
    minutes = {None: "0", "整": "0", "半": "30", "一刻": "15"}
    minute = minutes.get(minute_text) if minute_text in minutes else _integer(minute_text[:-1])
    if minute is None or len(minute) > 2 or int(minute) > 59:
        return None
    return parts["period"] or "", int(hour), int(minute), minute_text


def _time_text(clock, inherited=""):
    period, hour, minute, _ = clock
    kind = _PERIOD_KIND.get(period or inherited)
    hour = clock_target(hour, minute, kind)[0] if kind else hour
    return f"{_DAY.get(period, '')}{hour}:{minute:02}"


def _spoken_time(clock):
    period, hour, minute, part = clock
    if part in (None, "整", "半", "一刻"):
        suffix = part or ""
    else:
        suffix = f"{minute:02}分" if part.startswith("零") else f"{minute}分"
    return f"{period}{hour}点{suffix}"


def _clock_outputs(text, score_context):
    if not (clock := _clock(text)):
        return ()
    period, hour, minute, part = clock
    if not period and part is None:
        return () if hour == 1 else (_spoken_time(clock),)
    if score_context and not period and part and len(part) == 2 and part.endswith("分"):
        return (f"{hour}.{minute}分",)
    return _time_text(clock), _spoken_time(clock)


def _range_outputs(text):
    left_text, join, right_text = re.split(f"({_JOIN})", text, maxsplit=1)
    left, right = _clock(left_text), _clock(right_text)
    if left is None or right is None:
        return ()
    return (
        _time_text(left) + join + _time_text(right, left[0]),
        _spoken_time(left) + join + _spoken_time(right),
    )


def _replacements(kind, text, score_context):
    if kind == "range":
        return _range_outputs(text)
    if kind == "clock":
        return _clock_outputs(text, score_context)
    if kind == "quantity":
        return _quantity(text)
    if kind == "badge":
        return (text[:-2] + "X" + _digit_text(text[-1]),)
    if kind == "qq":
        number = re.split("号码|号", text, maxsplit=1)[1]
        return ("QQ " + digits,) if (digits := _integer(number, serial=True)) else ()
    if kind == "homophone":
        return ("车马过河",)
    return ()


def guard_output(source: str, candidate: str, fallback: str | None = None) -> str:
    """Accept a source-backed rewrite or publish the caller's trusted fallback."""
    if source == candidate:
        return source
    rejected = source if fallback is None else fallback
    offsets = {0}
    previous = 0
    for match in _SPAN.finditer(source):
        literal = source[previous:match.start()]
        original = match.group()
        score_context = source.endswith(_SCORE_PREFIXES, 0, match.start())
        choices = (original, *_replacements(match.lastgroup, original, score_context))
        offsets = {
            offset + len(literal) + len(choice)
            for offset in offsets
            if candidate.startswith(literal, offset)
            for choice in choices
            if candidate.startswith(choice, offset + len(literal))
        }
        if not offsets:
            return rejected
        previous = match.end()
    tail = source[previous:]
    return candidate if any(candidate[offset:] == tail for offset in offsets) else rejected
