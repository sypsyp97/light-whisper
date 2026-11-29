"""Seeded synthetic candidate annotations. Each row is (left, raw, right, form, action)."""

import json
import random
import re
from pathlib import Path


HERE = Path(__file__).resolve().parent
KEEP, NUMBER, TIME = range(3)
INTEGER, HOUR, DECIMAL, POINT_FEN = range(4)
DIGITS = "零一二三四五六七八九"
NUMERALS = "零〇一二两三四五六七八九十百千万亿"
RUN = re.compile(f"[{NUMERALS}]+")


def spoken(n):
    if n < 10:
        return DIGITS[n]
    if n < 100:
        return (DIGITS[n // 10] if n >= 20 else "") + "十" + (DIGITS[n % 10] if n % 10 else "")
    for unit, glyph in [(100_000_000, "亿"), (10_000, "万"), (1000, "千"), (100, "百")]:
        if n >= unit:
            head, rest = divmod(n, unit)
            return spoken(head) + glyph + (("零" if rest < unit // 10 else "") + spoken(rest) if rest else "")


# Shared lexemes with disjoint surrounding sentence templates. Every numeral in
# a lexical expression is supervised, including the second and later matches.
LEXICAL = """
一共 一起 一直 一致 一切 一样 一定 一般 一旦 一向 一再 一概 一贯 一时 一律 一味
一丝不苟 一言为定 一边 一旁 一面 一并 一如既往 一鼓作气 一举两得 一分为二 一目了然
一心一意 一帆风顺 一劳永逸 一视同仁 一知半解 一模一样 一举一动 一来一往 一朝一夕
一言一行 一针见血 一塌糊涂 一脉相承 一声不吭 一筹莫展 一成不变 一片狼藉 一鸣惊人
唯一 统一 万一 之一 第一时间 进一步 一派胡言 一往无前 独一无二 百里挑一 专一 单一 逐一
一齐 一晃 一瞬间 一侧 一块儿 一会儿 一会 一下 一阵子 一下子 一路上 一大早
一起床 一开口 一眨眼 一转眼 一方面 另一方面 一而再再而三 说一不二 言行不一
二话不说 二胡 二手 二维码 二维 三维 二氧化碳 二极管 二锅头 第二故乡 二泉映月
三心二意 三思而后行 再三 三番五次 三言两语 三五成群 三头六臂 三令五申 三长两短
举一反三 三顾茅庐 三思 三角形 三角函数 三脚架 三轮车 三明治 三文鱼 三部曲 三字经 三角洲
四面八方 四海为家 四通八达 四季如春 四平八稳 四分五裂 四面楚歌 四合院 四肢 四书五经
五花八门 五光十色 五颜六色 五湖四海 五体投地 五彩缤纷 五脏六腑 五味杂陈 五花肉 五官 五金
六神无主 六亲不认 六道轮回 六弦琴 七嘴八舌 七上八下 七零八落 七拼八凑 七手八脚 七情六欲
乱七八糟 七夕 七巧板 八面玲珑 八仙过海 八九不离十 八字 八角茴香 八卦 正儿八经
九牛一毛 九死一生 九霄云外 九九归一 九九乘法表 九曲回肠 九章算术 九寨沟 九泉之下
十全十美 十有八九 十拿九稳 十指连心 十恶不赦 十分感谢 十分重要 十分满意 十分开心
十字路口 十字架 十二生肖 十二星座 十二地支 十八罗汉 二十四节气 三十六计 七十二变
百年好合 百里挑一 百发百中 百感交集 百折不挠 百思不得其解 百依百顺 百花齐放 百姓 百货 百合
百科 百科全书 百灵鸟 百般 百家姓 百分之百 百闻不如一见 百折千回
千辛万苦 千方百计 千丝万缕 千军万马 千变万化 千钧一发 千真万确 千言万语 千篇一律
千千万万 千奇百怪 万无一失 万众一心 万事如意 万水千山 万紫千红 万象更新 万不得已
千万小心 万万没想到 成千上万 千家万户 不三不四 两全其美 两小无猜 进退两难 两手空空
两极分化 两厢情愿 两头为难 半斤八两 势不两立 两把刷子 两回事
周一 周二 周三 周四 周五 周六 星期一 星期二 星期三 星期四 星期五 星期六 礼拜一 礼拜二 礼拜三
礼拜四 礼拜五 礼拜六 五一 十一国庆 五四青年节 初一 初二 初三 正月十五 大年三十
三亚 四川 山西五台山 五台山 六安 三峡 五粮液 九阳 五菱 一汽 一加 三星 三菱 三洋 三元里
四方街 八宝粥 五月花 三角梅 二人转 九头鸟 八音盒 三棱镜 五指山 百慕大 十里坡
"""

# Held-out lexical families deliberately include terms absent from training.
UNSEEN = {
    "train": "",
    "cal": "一清二楚 不管三七二十一 六根清净 三足鼎立 九天揽月 东拼西凑 千山万水",
    "dev": "一毛不拔 二龙戏珠 三生有幸 四海升平 五谷丰登 六六大顺 七步成诗 八方来客 九转功成 十年树木",
}

# The three partitions use different literal sentence frames, including paired
# clock/score evidence for the exact same candidate. "|" separates alternatives.
BANK = {
    "train": {
        "lead": "|刚才说|他说|你看|请记下|后来才知道|这个项目|还是|上面写着|提到了|看到|我觉得|其实",
        "tail": "|。|了|的时候|的故事|这个词|，记一下|也可以|之后再说|的意思|真的",
        "amount": "|总数是|一共有|还剩|需要|准备|买了|拿到|加上|减少了|答案是|数字为|写成|有|大约|第|达到|净重|其中有|上轮得了",
        "unit": "个|本书|台机器|公斤|分|天|条|份|章|页|件|次|箱|克|元|人|号|米|厘米|分钟|分贝|分米|本|岁|点建议|步|间|辆|处|张|颗|段|行|朵|年|只|块|公里|秒|号线|号楼|号门|层|倍|",
        "device": "苹果|小米|华为|三星|iPhone |Pixel |版本|系统版本|机型|这款耳机型号是",
        "edition": " Pro| Pro Max| plus| Ultra| Max|版|代手机|系列|系统|手机壳|上市了|。",
        "clock": "|是|约在|定在|现在是|正好是|下午|明早|今晚|凌晨|从|早上|中午|那班车是|会议时间是|我会在|课程改到|时间是|已经|最后一班车是|闹钟响于|航班定于|评分活动定在|评分安排在",
        "event": "|。|出发|集合|开门|开会|到站|开始|开车|发车|离开|关门|来接我|起床|吃饭|准时出门|前到达|再打电话|的车|以后再来|结束|见|的火车|揭晓评分|开始评分|，大家准时来",
        "score": "评分是|评分|打了|得了|平均分是|这一轮只拿到|上次只得了|评委给出|评分高达|分数为|本题计|本次成绩是|最低给了|满意度是|换算得|满分十分给|裁判只给|今早我打|综合成绩|今天只得|评分结果为",
        "scoretail": "|。|，继续努力|才算合格|就达标|可以通过|的选手|才能出发|已经不错了|是最高分|左右|比上次低|及格了|，随后开会",
        "measure": "厚度为|加长了|换算成|增长|降噪达到|我花了|持续了|距离差|温度升高|长度为",
        "small": "有|还有|留|吃|大|多|少|快|慢|轻|重|再等|差|舒服|安静|随意|想要|再加|请给|认真|掌握|学了|稍微好",
    },
    "cal": {
        "lead": "|原文使用|大家讨论|刚看到|据说|我念到", "tail": "|吧|也成立|出现过|该怎么读|，有意思",
        "amount": "|总计|查到|箱中装着|共订购|大致是|要求填写|最多有|编号为", "unit": "间屋|班|罐|道题|场|名|把锁|份资料|公顷|元钱|英里|克重|列|个盒子|分|",
        "device": "尼康|荣耀|系统代号|选了联想|相机型号是", "edition": " SE|标准版|专业版|系列新品|有货吗",
        "clock": "|约好在|午后|站牌写着|我们约的时间是|裁判约在|开机时间定为|车票上写的是", "event": "|？|下楼|上班|赶去车站|会合|登机|开始答题|开放查分",
        "score": "换算总分为|加权平均得|测评给|你考了|今日得分为|音准只得|考核成绩", "scoretail": "|！|应该过线|获奖|仍然不够|才准进场",
        "measure": "零件长了|读数减少|多用掉|立柱间隔|还需要", "small": "少放|好看|稍远|便宜|温柔|再用|差了|磨掉",
    },
    "dev": {
        "lead": "|书里用了|他昨天说|我刚听见|这是|词条写作", "tail": "|啊|的解释|没听清|，你怎么看|挺特别",
        "amount": "|盘点发现|教室里放着|选用|账上还有|本次购买|投票得到|记录为|总共有", "unit": "支笔|项|道菜|部|张车票|户|本杂志|瓶|箱茶叶|匹|双鞋|分|户人家|公里远|",
        "device": "索尼|联想|显示器型号|新出的小米|路由器版本号", "edition": " Lite| mini|同时发布|折叠版|有现货",
        "clock": "|早班车预计|清晨|预计到站时间|我订的车在|考分公布改到|昨夜|碰头时间是", "event": "|！|返航|进站|停止入场|开播|到家|下班|恢复评分",
        "score": "评审打出|本轮我仅获|班级均分是|作文至少得|给我的积分是|技术项折合|我的成绩才", "scoretail": "|！|就能入围|才够格|不算高|才有资格登机",
        "measure": "监测结果约|放大了|距离估计|还剩下|噪声增大了", "small": "稍晚|缩短|挪动|往前|吃慢|再想|降低|涨了",
    },
}


def samples(split, count):
    rng = random.Random({"train": 41731, "cal": 60869, "dev": 79301}[split])
    b = {k: v.split("|") for k, v in BANK[split].items()}
    lex = [w for w in (LEXICAL + " " + UNSEEN[split]).split() if RUN.search(w)]
    lex_candidates = [(w[:m.start()], m[0], w[m.end():]) for w in lex for m in RUN.finditer(w)]

    def pick(key):
        return rng.choice(b[key])

    def new():
        family = rng.randrange(22)
        hour = spoken(rng.randrange(24))
        if hour == "二" and rng.randrange(2):
            hour = "两"
        minute = rng.choice([spoken(rng.randrange(1, 10)), spoken(rng.randrange(10, 60)),
                             "零" + spoken(rng.randrange(1, 10))])
        point = hour + "点" + minute + "分"
        if family < 6:
            l, n, r = rng.choice(lex_candidates)
            return pick("lead") + l, n, r + pick("tail"), INTEGER, KEEP
        if family == 6:
            return pick("small"), "一点", rng.choice(["", "儿", "点", "时间", "水", "东西", "。", "也没", "都不"]), HOUR, KEEP
        if family in (7, 8, 9, 10, 11):
            n = rng.choice([rng.randrange(1, 11), rng.randrange(11, 99), rng.randrange(100, 9999),
                            rng.randrange(10_000, 900_000_000)])
            num = spoken(n)
            if n == 2 and rng.randrange(2):
                num = "两"
            return pick("amount"), num, pick("unit"), INTEGER, NUMBER
        if family == 12:
            return pick("device"), spoken(rng.randrange(1, 100)), pick("edition"), INTEGER, NUMBER
        if family == 13:
            return pick("measure"), hour + "点" + "".join(rng.choices(DIGITS, k=rng.randrange(1, 5))), pick("unit"), DECIMAL, NUMBER
        if family in (14, 15, 16):
            return pick("clock"), hour + "点", pick("event"), HOUR, TIME
        if family in (17, 18):
            return pick("clock"), point, pick("event"), POINT_FEN, TIME
        if family in (19, 20):
            r = pick("scoretail")
            whole = rng.randrange(11) if rng.random() < .8 else rng.randrange(11, 101)
            return pick("score"), spoken(whole) + "点" + spoken(rng.randrange(1, 10)) + "分", r, POINT_FEN, NUMBER
        return pick("measure"), hour + "点" + spoken(rng.randrange(1, 10)) + "分", rng.choice(["米", "贝", "钟", "钱"]), POINT_FEN, NUMBER

    # Additional original annotations curated from an earlier in-project
    # synthetic corpus; partitions and their original wording are preserved.
    rows = set()
    for line in (HERE / "annotated.jsonl").read_text(encoding="utf-8").splitlines():
        s, l, n, r, f, y = json.loads(line)
        if s == split:
            rows.add((l, n, r, f, y))
    while len(rows) < count:
        l, n, r, f, y = new()
        # Dictation also puts numbers and set phrases in the same grammatical
        # frame. Vary outer context independently so frame membership by itself
        # is an unreliable way of identifying an idiom.
        if split == "train" and f == INTEGER and rng.random() < .65:
            neutral = rng.choice(["", "", "写的是", "提到", "有", "请记录", "说到", "他讲", "例如", "换成", "念作", "再看", "似乎是", "出现了", "看到", "我说", "当时是"])
            end = rng.choice(["", "。", "，然后继续", "左右", "这个说法", "吗", "！", "的事", "也一样", "不变"])
            if y == KEEP:
                a, n, b0 = rng.choice(lex_candidates)
                l, r = neutral + a, b0 + end
            elif rng.randrange(2):
                l, r = neutral, r + end
        if split == "train" and f == INTEGER and y == NUMBER and rng.random() < .25:
            # Counts and proper names share nearby nouns and discourse markers.
            # Keep unit-first examples, including single-character counts.
            r = rng.choice("位匹群头栋束枝把座幅名碗桶家册台盒瓶盘户碟艘所首部套双篇条片张列朵对只口扇排粒批果项支") + rng.choice(["", "新货", "。", "就够了", "也行"])
        if split == "train" and f == POINT_FEN and y == NUMBER and rng.random() < .2:
            if len(n.partition("点")[2]) == 2 and not r.startswith(("米", "钟", "钱", "贝")):
                l = rng.choice(["还能得", "这场我得", "至少要得", "只获", "分项计", "给选手", "按十分制打", "满分十分只给", "平均考", "最终获得", "我给这部电影"])
        if rng.random() < .3:
            a, b_raw, c, _, _ = new()
            other = a + b_raw + c
            if rng.randrange(2):
                l = other + rng.choice(["，", "；", "。", "然后"]) + l
            else:
                r += rng.choice(["，", "；", "。", "然后"]) + other
        rows.add((l, n, r, f, y))
    return sorted(rows)
