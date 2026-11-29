"""Independent constructed coverage. Numbers come from the integer oracle.

The same syntax/context templates recur, so report these separately from
handwritten unseen sentences. Fixture rows are generated in memory.
"""
from itertools import product


def spoken(value):
    digits = "零一二三四五六七八九"
    if value < 10:
        return digits[value]
    if value < 100:
        tens, ones = divmod(value, 10)
        return (digits[tens] if tens > 1 else "") + "十" + (digits[ones] if ones else "")
    for unit, word in [(10000, "万"), (1000, "千"), (100, "百")]:
        if value >= unit:
            high, low = divmod(value, unit)
            tail = spoken(low) if low else ""
            if 10 <= low <= 19:
                tail = "一" + tail
            if low and low < unit // 10:
                tail = "零" + tail
            return spoken(high) + word + tail


def generated_records():
    for n in [*range(1, 101), 101, 118, 190, 200, 999, 1000, 1010, 1108,
              4096, 8192, 10000, 10001, 10010, 10101, 100000, 10000000]:
        yield {"segments": ["库存剩下", ["quantity", spoken(n), str(n)], "个，请登记。"]}
    for h, m in product(range(1, 13), [1, 7, 10, 15, 29, 30, 48, 59]):
        minute = ("零" if m < 10 else "") + spoken(m)
        yield {"segments": ["请在", ["clock", spoken(h) + "点" + minute + "分",
                                      f"{h}:{m:02d}"], "来电。"]}
    for whole, decimal in product(range(1, 10), range(1, 10)):
        num = spoken(whole) + "点" + spoken(decimal)
        yield {"segments": ["选手得了", ["decimal", num, f"{whole}.{decimal}"], "分。"]}
    for lead, term, end in product(["编辑保留了", "原话提到了", "摘要引用了", "原稿收录了"],
                                   ["十二生肖", "一心一意", "三心二意", "七上八下", "十全十美",
                                    "失误", "实务", "食物", "九牛一毛", "万一", "千万小心"],
                                   ["，先照抄。", "，请核对。", "。"]):
        yield {"segments": [lead + term + end]}
