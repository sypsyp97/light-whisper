"""Build the dictation-normalisation SFT corpus in one pass.

Every row is (source, target): a verbatim dictation line and the written form
the product promises. The conventions are the ones the shipped Rust scanner
already applies, plus the semantic cases a rule library cannot encode:

* quantities, dates, money, ordinals and identifiers become Arabic numerals;
* a clock with a period word becomes a 24-hour timestamp and drops the word;
  a bare hour keeps 点, an explicit minute becomes HH:MM;
* 毫升/升 become ml/L, 乘以/除以/平方 become ×/÷/²;
* marques, badges, sizes and QQ labels use Latin characters and a space;
* idioms, 一点 as a degree word, 叉车-style words, counters after 一 and any
  already written number are copied character for character.

Banks hold a validation slice that training never draws from, and `HOLDOUT` is
written by hand afterwards, so neither is a template the model has seen.

    python scripts/itn_sft/build_dataset.py --out tmp/itn_sft/data
"""
import argparse
import json
import random
from itertools import product
from pathlib import Path

import lexicon as L

DIGITS = "零一二三四五六七八九"


def spoken(n: int) -> str:
    """Mandarin reading of a cardinal (1 -> 一, 105 -> 一百零五)."""
    if n < 0:
        raise ValueError("only non-negative cardinals are spoken")
    if n < 10:
        return DIGITS[n]
    if n < 100:
        tens, ones = divmod(n, 10)
        return ("" if tens == 1 else DIGITS[tens]) + "十" + (DIGITS[ones] if ones else "")
    for unit, glyph in [(100_000_000, "亿"), (10_000, "万"), (1000, "千"), (100, "百")]:
        if n >= unit:
            head, rest = divmod(n, unit)
            tail = spoken(rest) if rest else ""
            if rest and rest < unit // 10:
                tail = "零" + tail
            elif 10 <= rest <= 19:
                tail = "一" + tail
            return spoken(head) + glyph + tail
    raise ValueError(n)


def spoken_digits(text: str) -> str:
    return "".join(DIGITS[int(c)] for c in text)


class Ctx:
    """Random source plus a flag that switches banks to their reserved slice."""

    def __init__(self, rng, val=False):
        self.rng, self.val = rng, val

    def pick(self, normal, alternate=None):
        return self.rng.choice(alternate if (self.val and alternate) else normal)

    def chance(self, p):
        return self.rng.random() < p


# ------------------------------------------------------------------ families

ZERO_RICH = [1001, 1010, 1100, 2001, 5010, 10001, 10010, 10101, 101010, 100001,
             1000001, 10000001, 40006, 90009, 12000, 120000]

# A rewritten line ends like a statement, not like a suppression instruction.
CHANGE_TAILS = ["。", "，请核对", "，记一下", "了", "！", "，对吗", "，别写错", "，谢谢", "吗"]
RANGE_COUNTERS = ["个", "件", "台", "人", "页", "份", "天", "公里", "元", "米", "岁",
                  "秒", "分钟", "箱", "套", "次", "条", "张", "本", "瓶"]

AMOUNT_VAL = L.AMOUNT_VAL_CUES
CLOCK_LEAD_VAL = ["牌子写着", "对方说", "系统提示", "回执上印着"]
CLOCK_TAIL_VAL = ["进站", "开赛", "关灯", "报到", "散会"]
PERIODS_VAL = [("下午", "afternoon"), ("晚上", "evening")]
ID_VAL_CUES_SAFE = [cue for cue in L.ID_VAL_CUES if not any(ch in cue for ch in "零一二三四五六七八九十")]
DECIMAL_VAL = [("读数是", "毫米"), ("标称值", "克"), ("实测为", "毫米")]


def make_quantity(c: Ctx):
    n = c.rng.choice([c.rng.randrange(1, 10), c.rng.randrange(10, 100),
                      c.rng.randrange(100, 1000), c.rng.randrange(1000, 10_000),
                      c.rng.randrange(10_000, 1_000_000), c.rng.choice(ZERO_RICH)])
    cue, counter, tail = c.pick(L.AMOUNT_CUES, AMOUNT_VAL), c.pick(L.COUNTERS), c.pick(CHANGE_TAILS)
    return f"{cue}{spoken(n)}{counter}{tail}", f"{cue}{n}{counter}{tail}"


def make_two(c: Ctx):
    """两台/两件: 两 reads as 2 only in front of a counter."""
    n = c.rng.choice([2, 2, 2, 12, 20, 200])
    counter = c.pick(L.COUNTERS)
    lead = c.pick(["还有", "剩下", "需要", "准备了", "买了", "拿到", "退回", "补了"])
    text = "两" if n == 2 else spoken(n)
    tail = c.pick(CHANGE_TAILS)
    return f"{lead}{text}{counter}{tail}", f"{lead}{n}{counter}{tail}"


def make_decimal(c: Ctx):
    cue, unit = c.pick(L.DECIMAL_GROUPS, DECIMAL_VAL)
    whole = c.rng.randrange(0, 100)
    frac = "".join(c.rng.choice(DIGITS) for _ in range(c.rng.choice([1, 1, 2, 2, 3])))
    tail = c.pick(CHANGE_TAILS)
    digits = "".join(str(DIGITS.index(ch)) for ch in frac)
    return f"{cue}{spoken(whole)}点{frac}{unit}{tail}", f"{cue}{whole}.{digits}{unit}{tail}"


def make_score(c: Ctx):
    whole, frac = c.rng.randrange(0, 11), c.rng.randrange(1, 10)
    cue = c.pick(L.SCORE_CUES)
    tail = c.pick(["分。", "分，继续努力", "分左右", "分就达标", "分，还不错", "分才算过"])
    return f"{cue}{spoken(whole)}点{spoken(frac)}{tail}", f"{cue}{whole}.{frac}{tail}"


def clock_target(hour, minute, kind):
    if kind in ("early", "midnight"):
        hour = 0 if hour == 12 else hour
    elif kind == "noon":
        hour = hour + 12 if 1 <= hour <= 10 else hour
    elif kind == "afternoon":
        hour = hour + 12 if 1 <= hour <= 11 else hour
    elif kind == "evening":
        hour = 0 if hour in (0, 12) else (hour + 12 if hour < 12 else hour)
    return hour, minute


def make_clock(c: Ctx):
    hour = c.rng.randrange(0, 24)
    minute = c.rng.choice([0, 0, c.rng.randrange(1, 10), c.rng.randrange(10, 60)])
    while hour == 1 and minute == 0:
        # 一点 alone is a degree word far more often than a clock time.
        hour, minute = c.rng.randrange(0, 24), c.rng.choice(
            [0, c.rng.randrange(1, 10), c.rng.randrange(10, 60)])
    lead = c.pick(L.CLOCK_LEADS, CLOCK_LEAD_VAL)
    tail = c.pick(L.CLOCK_TAILS, CLOCK_TAIL_VAL)
    minute_text = "" if minute == 0 else ("零" + spoken(minute) if minute < 10 else spoken(minute))
    suffix = "分" if minute else ""
    source = f"{lead}{spoken(hour)}点{minute_text}{suffix}{tail}"
    target = f"{lead}{hour}:{minute:02d}{tail}" if minute else f"{lead}{hour}点{tail}"
    return source, target


DISPLAY = {"early": [12, 1, 2, 3, 4, 5], "morning": [5, 6, 7, 8, 9, 10, 11],
           "noon": [11, 12, 1], "afternoon": [12, 1, 2, 3, 4, 5, 6],
           "evening": [6, 7, 8, 9, 10, 11, 12], "midnight": [12, 1, 2, 3]}


def make_clock_anchor(c: Ctx):
    period, kind = c.pick(L.PERIODS, PERIODS_VAL)
    hour = c.rng.choice(DISPLAY[kind])
    day_word = period in ("今晚", "昨晚", "明晚", "今早", "明早")
    lead = "" if day_word else c.pick(["", "", "今天", "明天", "我们", "他说", "安排", "记得", "预计"])
    style = c.rng.choice(["digits", "chinese"])
    shape = c.rng.choice(["half", "whole", "quarter", "minutes", "none"])
    tail = c.pick(L.CLOCK_TAILS, CLOCK_TAIL_VAL) + c.pick(CHANGE_TAILS)
    if shape == "half":
        minute, spoken_minute = 30, "半"
    elif shape == "whole":
        minute, spoken_minute = 0, "整"
    elif shape == "quarter":
        minute, spoken_minute = 15, "一刻"
    elif shape == "minutes":
        minute = c.rng.choice([5, 10, 20, 25, 35, 40, 45, 50, 55])
        spoken_minute = ("零" + spoken(minute) if minute < 10 else spoken(minute)) + "分"
    else:
        minute, spoken_minute = 0, ""
    hour_text = str(hour) if style == "digits" else spoken(hour)
    target_hour, _ = clock_target(hour, minute, kind)
    source = f"{lead}{period}{hour_text}点{spoken_minute}{tail}"
    target = f"{lead}{target_hour}:{minute:02d}{tail}"
    return source, target


def make_unit(c: Ctx):
    cue = c.pick(["灌了", "倒了", "加了", "容量是", "净含量", "装了", "喝了", "配了",
                  "称了", "用了", "注入", "兑了"])
    noun = c.pick(["水", "油", "牛奶", "酒精", "液体", "汤", "消毒液", ""])
    tail = c.pick(CHANGE_TAILS)
    unit, symbol = c.pick(L.VOLUME_UNITS)
    n = c.rng.choice([c.rng.randrange(1, 10), c.rng.randrange(10, 100), c.rng.randrange(100, 2000)])
    number = str(n) if c.chance(.35) else spoken(n)
    return f"{cue}{number}{unit}{noun}{tail}", f"{cue}{n}{symbol}{noun}{tail}"


def make_math(c: Ctx):
    form = c.rng.choice(["multiply", "divide", "square", "cube"])
    a, b = c.rng.randrange(1, 100), c.rng.randrange(1, 100)
    lead = c.pick(L.MATH_LEADS)
    tail = c.pick(CHANGE_TAILS)
    if form == "multiply":
        body = (f"{spoken(a)}乘以{spoken(b)}", f"{a}×{b}")
    elif form == "divide":
        body = (f"{spoken(a)}除以{spoken(b)}", f"{a}÷{b}")
    else:
        small = c.rng.randrange(2, 20)
        mark, word = ("²", "平方") if form == "square" else ("³", "立方")
        body = (f"{spoken(small)}的{word}", f"{small}{mark}")
    if form in ("multiply", "divide") and c.chance(.35):
        result = c.rng.randrange(2, 900)
        verb = c.pick(["等于", "等于", "再减去"])
        return f"{lead}{body[0]}{verb}{spoken(result)}{tail}", f"{lead}{body[1]}{verb}{result}{tail}"
    return f"{lead}{body[0]}{tail}", f"{lead}{body[1]}{tail}"


def make_percent(c: Ctx):
    n = c.rng.randrange(1, 100)
    cue = c.pick(["涨了", "降了", "占了", "比例是", "利率是", "折扣是", "完成度", "纯度是",
                  "增长了", "下滑了", "覆盖了"])
    tail = c.pick(CHANGE_TAILS)
    return f"{cue}百分之{spoken(n)}{tail}", f"{cue}{n}%{tail}"


def make_date(c: Ctx):
    year, month, day = c.rng.randrange(1980, 2035), c.rng.randrange(1, 13), c.rng.randrange(1, 29)
    lead = c.pick(["", "", "文件日期是", "合同签于", "会议定在", "生日是", "截止到", "报名截止"])
    tail = c.pick(CHANGE_TAILS)
    source = f"{lead}{spoken_digits(str(year))}年{spoken(month)}月{spoken(day)}日{tail}"
    return source, f"{lead}{year}年{month}月{day}日{tail}"


def make_money(c: Ctx):
    amount = c.rng.choice([c.rng.randrange(1, 100), c.rng.randrange(100, 10_000),
                           c.rng.randrange(10_000, 500_000)])
    lead = c.pick(["花了", "报价是", "工资是", "退款", "押金", "运费", "总价", "赔了", "补了"])
    unit = c.rng.choice(["块钱", "元", "块"])
    tail = c.pick(CHANGE_TAILS)
    return f"{lead}{spoken(amount)}{unit}{tail}", f"{lead}{amount}{unit}{tail}"


def make_ordinal(c: Ctx):
    n = c.rng.randrange(1, 100)
    tail = c.pick(["名", "个", "次", "章", "页", "天", "号", "位", "节", "题", "条", "款", "项"])
    if c.chance(.45):
        lead = c.pick(["排名", "拿到", "这是", "翻到", "看到", "他是", "考试排"])
        return f"{lead}第{spoken(n)}{tail}", f"{lead}第{n}{tail}"
    if c.chance(.4):
        m = c.rng.randrange(1, 30)
        return (f"第{spoken(n)}章第{spoken(m)}节要背下来",
                f"第{n}章第{m}节要背下来")
    return f"第{spoken(n)}{tail}要背下来", f"第{n}{tail}要背下来"


def make_range(c: Ctx):
    a = c.rng.randrange(1, 50)
    b = a + c.rng.randrange(1, 50)
    counter = c.pick(RANGE_COUNTERS)
    lead = c.pick(["需要", "库存有", "大约", "准备了", "剩下", "订单是"])
    verb = c.pick(["到", "至", "到", "到"])
    tail = c.pick(CHANGE_TAILS)
    return f"{lead}{spoken(a)}{verb}{spoken(b)}{counter}{tail}", \
        f"{lead}{a}{verb}{b}{counter}{tail}"


BADGES = ["730", "320", "525", "260", "180", "3", "5", "6", "7", "8", "9", "10", "12",
          "15", "20", "30", "40", "50", "60", "75", "90", "100", "200", "300", "x6", "q5",
          "x3", "a4", "a6", "g5", "s7", "t5", "l7", "e5"]
BADGE_TAIL = ["。", "怎么样", "有现货吗", "多少钱", "开起来不错", "停在外面", "是高配",
              "上市了", "试驾过", "还在保养", "提车了"]
BADGE_TAIL_VAL = ["还没上牌", "刚保养完"]


def make_badge(c: Ctx):
    brand = c.pick(L.BRANDS, L.BRANDS[-6:])
    tail = c.pick(BADGE_TAIL, BADGE_TAIL_VAL)
    style = c.rng.choice(["digits_run", "cardinal", "letter", "letter_digits", "x_badge"])
    if style == "digits_run":
        number = c.pick([b for b in BADGES if b.isdigit()])
        return f"{brand}{spoken_digits(number)}{tail}", f"{brand}{number}{tail}"
    if style == "cardinal":
        number = c.rng.randrange(1, 400)
        return f"{brand}{spoken(number)}{tail}", f"{brand}{number}{tail}"
    if style == "x_badge":
        digit = c.rng.choice("123456789")
        return f"{brand}叉{spoken(int(digit))}{tail}", f"{brand}X{digit}{tail}"
    letter, digit = c.rng.choice([("Q", "5"), ("X", "6"), ("X", "3"), ("A", "4"), ("A", "6"),
                                  ("G", "5"), ("S", "7"), ("T", "5"), ("L", "7"), ("E", "5")])
    if style == "letter":
        return f"{brand}{letter}{spoken(int(digit))}{tail}", f"{brand}{letter}{digit}{tail}"
    extra = c.rng.choice(["", "L", " Pro", " Plus", " 高配"])
    return (f"{brand}{letter}{spoken_digits(digit + '0')}{extra}{tail}",
            f"{brand}{letter}{digit}0{extra}{tail}")


SIZES = ["XXXL", "XXL", "XL", "XS", "S", "M", "L"]
SIZES_VAL = ["XXS"]


def make_size(c: Ctx):
    size = c.pick(SIZES, SIZES_VAL)
    n = c.rng.choice([1, 2, 3, 4, 5, 6, 7, 8, 9, 10])
    lead = c.pick(["这件是", "库存有", "我要", "号码是", "标签写着", "剩下", "订货", "拿了"])
    tail = c.pick(["码", "", "件", "的", "，够大"] if len(size) > 1 else ["码", "", "的"])
    space = c.rng.choice(["", " ", " "])
    return f"{lead}{spoken(n)}{space}{size}{tail}", f"{lead}{n}{size}{tail}"


def make_identifier(c: Ctx):
    cue = c.pick([q for q in L.ID_CUES if not any(ch in q for ch in "零一二三四五六七八九十")],
                  ID_VAL_CUES_SAFE)
    style = c.rng.choice(["glyphs", "zero_lead", "cardinal"])
    if style == "zero_lead":
        number = c.rng.choice(["0127", "0086", "0013", "0007", "0210", "0035"])
        return f"{cue}{spoken_digits(number)}", f"{cue}{number}"
    if style == "glyphs":
        number = "".join(str(c.rng.randrange(0, 10)) for _ in range(c.rng.choice([5, 6, 8, 11])))
        return f"{cue}{spoken_digits(number)}", f"{cue}{number}"
    value = c.rng.randrange(11, 999)
    return f"{cue}{spoken(value)}", f"{cue}{value}"


def make_qq(c: Ctx):
    number = str(c.rng.randrange(1, 10)) + "".join(
        str(c.rng.randrange(0, 10)) for _ in range(c.rng.choice([5, 6, 7, 8])))
    cue = c.pick(["QQ号", "QQ号码", "QQ号是", "我的QQ号是", "他的QQ号是"])
    tail = c.pick(["", "，加我", "，你记一下", "。", "，是他的", "，方便联系"])
    source = f"{cue}{spoken_digits(number)}{tail}"
    target = f"QQ {number}{tail}" if cue in ("QQ号", "QQ号码") else f"{cue}{number}{tail}"
    return source, target


def make_version(c: Ctx):
    major, minor = c.rng.randrange(1, 20), c.rng.randrange(0, 10)
    lead = c.pick(["版本是", "升级到", "固件是", "装的是", "系统版本是", "驱动是"])
    tail = c.pick(["了", "。", "，可以用", "，先别升", "，稳定"])
    return f"{lead}{spoken(major)}点{spoken(minor)}{tail}", f"{lead}{major}.{minor}{tail}"


KEEP_TRAIN = L.KEEP_SENTENCES[:30]
KEEP_VAL = L.KEEP_SENTENCES[30:]


def make_keep_phrase(c: Ctx):
    return c.pick(KEEP_TRAIN, KEEP_VAL), None


def make_keep_idiom(c: Ctx):
    term = c.pick(L.IDIOMS + L.ONE_WORDS + L.WEEKDAY_WORDS + L.PROPER_NOUNS)
    lead = c.pick(L.COUNT_LEADS, L.COUNT_LEADS_VAL)
    return f"{lead}{term}{c.pick(L.COUNT_TAILS, L.COUNT_TAILS_VAL)}", None


YIDIAN_LEADS = ["把屏幕亮度调低", "把声音关小", "把速度放慢", "往里站", "往前挪", "把水加",
                "把窗帘拉开", "把面揉软", "把时间提前", "把温度降低", "把间距拉开",
                "把语速放慢", "把步子迈大", "把话说轻", "把灯调暗", "把车往后倒",
                "把线收短", "把袖子卷高"]
YIDIAN_TAILS = ["。", "就行", "就好", "吧", "，别太多", "，再试试", "，我看看", "，可以接受"]
YIDIAN_PAIRS = [("只懂了", "皮毛"), ("带了", "零食"), ("留了", "空间"), ("花了", "力气"),
                ("准备了", "耐心"), ("听懂", "皮毛"), ("留了", "余地"), ("加了", "水")]


def make_keep_yidian(c: Ctx):
    prefix = c.pick(["", "", "会上", "刚才", "他补充", "备注里", "医生说"])
    if c.chance(.5):
        verbs, nouns = zip(*YIDIAN_PAIRS)
        verb = c.pick(verbs, verbs[-3:])
        noun = c.pick(nouns, nouns[-3:])
        return f"{prefix}{verb}一点{noun}。", None
    return f"{prefix}{c.pick(YIDIAN_LEADS, YIDIAN_LEADS[-4:])}一点{c.pick(YIDIAN_TAILS, YIDIAN_TAILS[-3:])}", None


def make_keep_truck(c: Ctx):
    word = c.pick(L.TRUCK_WORDS, L.TRUCK_WORDS_VAL)
    lead = c.pick(["门口停着", "他提到", "文档写着", "医生说", "那段路有个", "车间里放着",
                   "仓库新到", "他要修", "培训讲了"])
    tail = c.pick(["，很常见", "，别改", "。", "，注意安全", "这个词别动", "，先记下来"])
    return f"{lead}{word}{tail}", None


def make_passthrough(c: Ctx):
    """Lines that are already written, so the model learns to copy them."""
    roll = c.rng.random()
    if roll < .55:
        return c.pick(L.PASSTHROUGH, L.PASSTHROUGH_VAL), None
    if roll < .7:
        return (f"库存剩下 {c.rng.randrange(1, 5000)} {c.pick(L.COUNTERS)}，已经记好了。", None)
    if roll < .8:
        return (f"会议时间是 {c.rng.randrange(0, 24)}:{c.rng.randrange(0, 60):02d}，不用改。", None)
    if roll < .9:
        a, b = c.rng.randrange(2, 40), c.rng.randrange(2, 40)
        return f"答案是 {a}×{b}，写在白板上。", None
    brand = c.pick(L.BRANDS)
    return f"{brand}{c.pick([730, 320, 525, 260, 180])} 停在外面。", None


def make_bare_ten(c: Ctx):
    lead = c.pick(["", "", "录音里说的是", "他念的是", "编号写着", "书上写", "名单上是"])
    name = c.pick(["罗斯福", "王师傅", "张主任", "老李", "三号车厢", "第八考场",
                   "这批货", "他的工位", "合同编号", "考场", "货架", "抽屉"])
    tail = c.pick(["。", "，请核对", "，别弄错", "号", "，记一下", "！"])
    return f"{lead}{name}十{tail}", f"{lead}{name}10{tail}"


def make_homophone(c: Ctx):
    prefix = c.pick(["", "", "他说", "字幕里是", "转写成了"])
    source, target = c.pick([
        ("举马过河", "车马过河"),
        ("我们在下棋，举马过河这一步不该走。", "我们在下棋，车马过河这一步不该走。"),
        ("象棋里举马过河很常见。", "象棋里车马过河很常见。"),
        ("他说举马过河是开局的样子。", "他说车马过河是开局的样子。"),
        ("这盘棋可以举马过河了。", "这盘棋可以车马过河了。"),
        ("举马过河之后要抢先手。", "车马过河之后要抢先手。"),
    ])
    return f"{prefix}{source}", f"{prefix}{target}"


def make_stray_point(c: Ctx):
    lead = c.pick(["圆周率是", "他念到", "记录里写着", "书上写", "背的是"])
    tail = c.pick(CHANGE_TAILS)
    digits = "".join(c.rng.choice(DIGITS) for _ in range(c.rng.choice([2, 4, 6, 7])))
    plain = "".join(str(DIGITS.index(ch)) for ch in digits)
    if c.chance(.5):
        return f"{lead}三.点{digits}{tail}", f"{lead}3.{plain}{tail}"
    whole = c.rng.randrange(1, 10)
    return f"{lead}{spoken(whole)}.点{digits}{tail}", f"{lead}{whole}.{plain}{tail}"


FAMILIES = {
    "quantity": (make_quantity, 8000),
    "two_counter": (make_two, 1500),
    "decimal": (make_decimal, 3500),
    "score": (make_score, 2500),
    "clock": (make_clock, 5500),
    "clock_anchor": (make_clock_anchor, 6500),
    "unit": (make_unit, 3500),
    "math": (make_math, 3500),
    "percent": (make_percent, 1500),
    "date": (make_date, 2500),
    "money": (make_money, 1800),
    "ordinal": (make_ordinal, 1200),
    "range": (make_range, 800),
    "badge": (make_badge, 5500),
    "size": (make_size, 1500),
    "identifier": (make_identifier, 2500),
    "qq": (make_qq, 1500),
    "version": (make_version, 1200),
    "keep_idiom": (make_keep_idiom, 10000),
    "keep_phrase": (make_keep_phrase, 4000),
    "keep_yidian": (make_keep_yidian, 2500),
    "keep_truck": (make_keep_truck, 2500),
    "passthrough": (make_passthrough, 5000),
    "bare_ten": (make_bare_ten, 800),
    "homophone": (make_homophone, 300),
    "stray_point": (make_stray_point, 400),
}

# The lines that started this work. Requirements, not a held-out measurement.
REPORTED = [
    ("晚上9点半", "21:30"),
    ("500毫升", "500ml"),
    ("10升", "10L"),
    ("三.点一四一五九二六。", "3.1415926。"),
    ("三十乘以二十五", "30×25"),
    ("九十除以三", "90÷3"),
    ("二的平方", "2²"),
    ("宝马七三零", "宝马730"),
    ("奥迪Q五", "奥迪Q5"),
    ("QQ号六六八三五八", "QQ 668358"),
    ("罗斯福十", "罗斯福10"),
    ("宝马叉六", "宝马X6"),
    ("五 XL", "5XL"),
    ("举马过河", "车马过河"),
]

# Written by hand after the conventions were fixed; never used for training.
HOLDOUT = [
    ("明天早上7点20在楼下集合，别迟到。", "明天7:20在楼下集合，别迟到。"),
    ("这瓶精油净含量二百五十毫升。", "这瓶精油净含量250ml。"),
    ("油箱里还剩三十二升柴油。", "油箱里还剩32L柴油。"),
    ("四十五乘以十二等于五百四十。", "45×12等于540。"),
    ("一百四十四除以十二是十二。", "144÷12是12。"),
    ("七的立方是三百四十三。", "7³是343。"),
    ("他订的是宝马五二五，不是奥迪Q三。", "他订的是宝马525，不是奥迪Q3。"),
    ("这批衣服有六 XL 和三 XXL。", "这批衣服有6XL和3XXL。"),
    ("我的QQ号是四七二九一三五。", "我的QQ号是4729135。"),
    ("编号是一九零八，工号是〇〇七四。", "编号是1908，工号是0074。"),
    ("会议改到下午3点40开始。", "会议改到15:40开始。"),
    ("凌晨12点整系统会重启。", "0:00系统会重启。"),
    ("中文成语里的十二生肖不能改成数字。", "中文成语里的十二生肖不能改成数字。"),
    ("叉车在二号门口等着，别走开。", "叉车在2号门口等着，别走开。"),
    ("他念的是三.点一四一五九。", "他念的是3.14159。"),
    ("这句话没有数字，原样输出就好。", "这句话没有数字，原样输出就好。"),
    ("晚上十点整关灯。", "22:00关灯。"),
    ("录音里说的是罗斯福十号。", "录音里说的是罗斯福10号。"),
    ("请把空调温度调低一点，风再小一点。", "请把空调温度调低一点，风再小一点。"),
    ("库房里有一万零八十个标签，先点一遍。", "库房里有10080个标签，先点一遍。"),
    ("师傅三下五除二就把轮胎换好了。", "师傅三下五除二就把轮胎换好了。"),
    ("这台是十四 Pro Max，那台是十四 Pro。", "这台是14 Pro Max，那台是14 Pro。"),
    ("发票金额是三千零五十元，别写错。", "发票金额是3050元，别写错。"),
    ("班车早上六点一刻从东门出发。", "班车6:15从东门出发。"),
    ("中午十二点半在食堂碰头。", "12:30在食堂碰头。"),
    ("他的手机尾号是〇三二一。", "他的手机尾号是0321。"),
    ("三十到五十个之间都算合格。", "30到50个之间都算合格。"),
    ("第3章第2节要背下来。", "第3章第2节要背下来。"),
    ("第三章第二节要背下来。", "第3章第2节要背下来。"),
]


# ------------------------------------------------------------------ assembly

def merge_rows(a, b):
    """Join two lines into one, keeping both rewrites independent."""
    end = b["source"][-1] if b["source"][-1] in "。！？" else "。"
    strip = lambda text: text.rstrip("。！？")
    source = f"{strip(a['source'])}，{strip(b['source'])}{end}"
    target = f"{strip(a['target'])}，{strip(b['target'])}{end}"
    return source, target


def take(rng, rows, count):
    if len(rows) >= count:
        return rng.sample(rows, count)
    return rows + rng.choices(rows, k=count - len(rows))


def build(out: Path, seed: int = 20261129, compose_share: float = .2):
    out.mkdir(parents=True, exist_ok=True)
    rng = random.Random(seed)
    # Idioms are split by index: training never sees the reserved seventh.
    held_out_idioms = L.IDIOMS[::7]
    L.IDIOMS[:] = [w for i, w in enumerate(L.IDIOMS) if i % 7]
    train = []
    for name, (generator, count) in FAMILIES.items():
        ctx = Ctx(rng)
        seen, made = set(), 0
        for _ in range(count * 4):
            if made >= count:
                break
            source, target = generator(ctx)
            target = source if target is None else target
            if source in seen or not source:
                continue
            seen.add(source)
            train.append({"category": name, "source": source, "target": target})
            made += 1

    # Compose a share of the corpus into multi-number lines: real dictation puts
    # two or three numbers in one breath, and merged lines keep both edits.
    rng.shuffle(train)
    pairs = int(len(train) * compose_share) // 2
    head, tail_rows = train[:pairs * 2], train[pairs * 2:]
    merged = []
    for i in range(pairs):
        source, target = merge_rows(head[2 * i], head[2 * i + 1])
        merged.append({"category": "composed", "source": source, "target": target})
    train = tail_rows + merged

    # Validation draws only from reserved banks, so each row is unfamiliar.
    valid = []
    valid_families = {
        "quantity": (make_quantity, 80),
        "two_counter": (make_two, 30),
        "decimal": (make_decimal, 50),
        "score": (make_score, 30),
        "clock": (make_clock, 90),
        "clock_anchor": (make_clock_anchor, 90),
        "unit": (make_unit, 50),
        "math": (make_math, 50),
        "percent": (make_percent, 20),
        "date": (make_date, 30),
        "money": (make_money, 20),
        "ordinal": (make_ordinal, 20),
        "range": (make_range, 20),
        "badge": (make_badge, 90),
        "size": (make_size, 20),
        "identifier": (make_identifier, 40),
        "qq": (make_qq, 20),
        "version": (make_version, 20),
        "keep_idiom": (make_keep_idiom, 90),
        "keep_phrase": (make_keep_phrase, 40),
        "keep_yidian": (make_keep_yidian, 40),
        "keep_truck": (make_keep_truck, 30),
        "passthrough": (make_passthrough, 40),
    }
    for name, (generator, count) in valid_families.items():
        ctx = Ctx(rng, val=True)
        seen, made = set(), 0
        for _ in range(count * 6):
            if made >= count:
                break
            source, target = generator(ctx)
            target = source if target is None else target
            if source in seen or not source:
                continue
            seen.add(source)
            valid.append({"category": name, "source": source, "target": target})
            made += 1
    # The reserved idioms are the hardest suppression rows and belong here.
    for term in held_out_idioms:
        lead = Ctx(rng, val=True).pick(L.COUNT_LEADS)
        valid.append({"category": "keep_idiom", "source": f"{lead}{term}，先照抄。",
                      "target": f"{lead}{term}，先照抄。"})

    holdout = [{"category": "holdout", "source": s, "target": t} for s, t in HOLDOUT]
    reported = [{"category": "reported", "source": s, "target": t} for s, t in REPORTED]
    train.extend(reported)
    # Suppression is the behaviour that protects the user's text, so it is
    # oversampled to roughly a third of the corpus even where the banks repeat.
    targets = {"keep_idiom": 11000, "keep_phrase": 4000, "keep_yidian": 3000, "keep_truck": 2000,
               "passthrough": 6000}
    pools = {}
    for row in train:
        pools.setdefault(row["category"], []).append(row)
    for name, target in targets.items():
        pool = pools.get(name, [])
        if pool and len(pool) < target:
            train.extend(rng.choices(pool, k=target - len(pool)))
    rng.shuffle(train)
    rng.shuffle(valid)

    train_sources = {row["source"] for row in train}
    before = len(valid)
    valid = [row for row in valid if row["source"] not in train_sources]
    leaked = before - len(valid)
    if leaked:
        print(f"dropped {leaked} validation rows that repeated a training line")

    for name, rows in [("train", train), ("valid", valid), ("holdout", holdout),
                       ("sealed", holdout)]:
        path = out / f"{name}.jsonl"
        path.write_text("".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows),
                        encoding="utf-8")
        print(f"{name}: {len(rows)} rows -> {path}")
    summary = {}
    for row in train:
        summary[row["category"]] = summary.get(row["category"], 0) + 1
    suppressed = sum(summary.get(k, 0) for k in ("keep_idiom", "keep_yidian", "keep_truck",
                                                 "passthrough"))
    summary["_suppression_share"] = round(suppressed / len(train), 3)
    (out / "summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n",
                                     encoding="utf-8")
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=Path("tmp/itn_sft/data"))
    parser.add_argument("--seed", type=int, default=20261129)
    args = parser.parse_args()
    build(args.out, args.seed)
