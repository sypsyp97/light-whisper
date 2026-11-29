"""Original synthetic candidate annotations. No recordings, logs or external corpora."""
from dataclasses import dataclass
import random

DIGITS = "零一二三四五六七八九"
RESERVED = ("苹果十三", "ios十三", "九点二十五分", "十六点零八分", "十二生肖", "一点五kg",
            "上轮只得了六点七分", "今天那班车是六点七分")


def spoken(n):
    if n < 10:
        return DIGITS[n]
    tens, units = divmod(n, 10)
    return (DIGITS[tens] if tens > 1 else "") + "十" + (DIGITS[units] if units else "")


@dataclass(frozen=True)
class Row:
    family: str
    clock: bool
    positive: bool
    left: str
    span: str
    right: str

    @property
    def text(self):
        return self.left + self.span + self.right


# The two banks use different sentence frames, brand/edition words, ordinary
# expressions and clock-denial vocabulary. Common function words will recur.
BANKS = {
    "train": {
        "lead": "|刚发布的|试试看这款|我想修一下|店员推荐|预算够得上|同事借给我一部|开箱看看|请帮忙查一下|打算换成",
        "brand": "苹果 小米 三星 华为 一加 红米 真我 魅族 iphone ios ipad pixel redmi galaxy oppo mate nova 骁龙 骁龙处理器",
        "edition": "Pro ProMax MAX Plus mini Ultra Air 专业版 旗舰版 青春版 至尊版 标准版",
        "series": "|配的是|店里的|新出的|在用|那款|老款的|极光|雷鸟|天行|新月|星火",
        "tail": "|。|，下周发货|好用吗|支持升级|缺货了|的镜头|发布会|上市了|配件|如何刷机|的系统|手机壳|已经停产|屏幕多大",
        "fruit": "苹果 小米 红米",
        "homonym": "荣耀 一加 小米 苹果 麒麟 骁龙",
        "story": "载有余 兄弟 姐妹 仙子 骑士 人传说 首歌 壮士 谐音 句诗 味菜 号线 一族 几何 角阵",
        "qty": "个 斤 箱 袋 筐 粒 公斤 棵 公顷 元 块 颗 盘 枚 捆 份 株 串 升 瓶 公斤重 批 担 种味道 种吃法 摞",
        "plainlead": "你说有|她挑了|分到了|盘子里有|还差|从楼上拿|我们在找|名单列了|大概需要|隔壁搬来|按要求分",
        "plain": "本书 个版本 分钱 度电 位老师 条路线 层楼 把椅子 个苹果 岁 人 行诗 年 卷 章 回 页 块钱 日 集 球 班 条线 号门 代祖先 倍 儿童 只鸟 种语言 场电影 天后再说",
        "titles": "少林|太行|江南|金陵|燕云|长安|武林|蜀中",
        "roles": "钗 杰 妹 侠 太保 郎 客 义 剑 门徒 骑 将 士 怪",
        "idioms": "一/心一意 三/思而行 四/海为家 五/花八门 七/上八下 八/面玲珑 九/牛一毛 十/全十美 一/丝不苟 两/袖清风 十八/罗汉 三/山五岳 二/泉映月 五/音不全 四/大名著 六/神无主 九/霄云外",
        "times": "|订在|请在|开始时间是|今晚|今天上午|明天凌晨|到站时间|提前到|闹钟设成|会议在|现在正好|约到下午|闭店时间是|每天早上|就在|等到|我记得是|差不多|大概|约的是|我看|那就|等你到|他说明天|我们可以在|如果是",
        "events": "|。|集合|出发|左右到|以后再联系|了|前交稿|正式开播|开始上课|准时开门|，记得提醒我|刚过|的火车|再说|见|见面吧|吧|再过去|之前|过来一下|回来找我|也行|没问题",
        "scale": "最后只打了|满分是|综合得分为|她为选手打了|扣掉|比上次高|平均评分是|最终拿到|这道题值|积分为|裁判给了|折算成|请给演员评|我的判断是能考|奖品要求拿到|表现只能评|综合各项扣",
        "scoretail": "|。|，还有进步空间|以上才通过|以下将淘汰|左右|就够了|算良好|的差距|才算合格",
        "unit": "钟 钟左右 贝 贝左右 米 米长 钱 钱一张",
        "section": "请把编号|我会对第|接口规范中的|根据条款|实现库的版本|合同条目",
        "action": "别说明 支已更新 组列出 类整理 析一遍 解描述",
        "measure": "河水涨了|噪音增加|持续|只花了|测出来是|相差|每次都会增加|换算结果是",
    },
    "cal": {
        "lead": "|新买的|我们测了|正在体验|展台有|这是|帮我预订|打算评测",
        "brand": "佳能 尼康 华硕 红魔 诺基亚 天玑 macos realme honor oneplus poco",
        "edition": "se Fe Flip XR XL 纪念版 轻享版",
        "series": "|预订的是|我拿到|今年的|墨羽|风铃|金砂",
        "tail": "|？|的续航|还有货吗|下月量产|刚激活|进入评测|，颜色还挺漂亮",
        "fruit": "有机苹果 山区小米 鲜红米",
        "homonym": "丰收小米 小麒麟 新荣耀",
        "story": "门将 翼凤 册传记 人帮 派神功 舞曲",
        "qty": "托 罐 斗 麻袋 基地 菜篮 克重 船 盘半",
        "plainlead": "门口贴着|送来|招了|箱子里装着|出镜的一共有|大约还有",
        "plain": "本期刊 把锁 排椅子 道题 期指南 本护照 根绳 片树叶 道菜 页纸",
        "titles": "塞北|泉城|珠江|山南|河洛",
        "roles": "秀 神将 徒 友 剑客 门生",
        "idioms": "一/举两得 三/心二意 四/通八达 五/彩斑斓 六/韬三略 七/步成诗 八/方支援 九/天揽月 十/拿九稳",
        "times": "|首场安排在|我准备明早|预报说今晚|夜班是|营业到|维修从|铃声响于|查表可知|预估今晚|发消息说|正巧赶上",
        "events": "|。|碰头|停止发车|再联系客户|才去现场|已经离港|开始售票|下楼接你|前来一趟",
        "scale": "算下来能得|今年的加权分为|卷面有|投票环节获|评委只肯给|他的考分是|素描我给|系统少算了",
        "scoretail": "|。|就可以录取|刚好过线|还差一些|比较靠前|能评良好|，这题真难",
        "unit": "钟时间 钟以内 贝强度 米宽 钱成本",
        "section": "文档里的|请依据条目|参考编号|草案的条目",
        "action": "解说明 别处理 配到各岗 析原因",
        "measure": "电费差|广告持续了|刻度数是|下潜深度为|只用了",
    },
    "dev": {
        "lead": "|仓库收到|体验店摆着|最近在用|打听一下|新系统跑在|订单上写的是|父亲看中|退货单里填了",
        "brand": "荣耀 索尼 联想 努比亚 灵耀 gopro surface vivo xperia honor windows oneplus",
        "edition": "LITE neo Edge Slim Fold 典藏版 增强版 尊享版 基础版",
        "series": "|同事带的|上次选了|返场的|体验过|首发的|星舟|青鸟|飞鱼",
        "tail": "|！|，问问有没有现货|还有库存吗|的电池|今年推出|开售|的充电器|刚更新|主摄坏了|信号怎么样",
        "fruit": "青苹果 黄小米 糯小米",
        "homonym": "红苹果 黑小米 金麒麟 无上荣耀",
        "story": "世同堂 童子 弟子 道菜 书院 风云录 羽士 骏图 兄妹 阵法 使者 门派",
        "qty": "筐半 桶 吨 车 匣 盒 堆 架 担半 小袋 公斤半 包 件 篮 盏 勺 品种",
        "plainlead": "教室里数出|社团安排了|我们领到|桌上摆着|我抄下|对方留下|按清单提取|请列出",
        "plain": "座房 篇稿 对新人 项任务 名选手 支笔 幅画 部影片 期杂志 袋饼干 路车 双鞋 届年会 池水 道工序 匹马 次机会 间商铺 種方式 户人家",
        "titles": "巴蜀|辽东|朔北|华山|雁门|洛阳",
        "roles": "雄 勇士 仙 奇 才子 隐 公子 豪 学士",
        "idioms": "一/鸣惊人 三/顾茅庐 四/季平安 五/湖四海 六/亲不认 七/嘴八舌 八/仙过海 九/死一生 十/有八九 十二/星座 一/唱一和 三/番两次 六/朝古都 五/行相生",
        "times": "|时刻表标的是|预计清晨|周日傍晚|请改约在|广播报时|打烊定在|正午|车票显示|营业从",
        "events": "|！|结束|再敲门|抵达机场|准点检票|前归还|请关灯|后停止入场|，就这么定|响铃",
        "scale": "评审打出|该科考了|主观题计|折合|客队落后|演技我评|分数达到|音乐项得|相较基线多",
        "scoretail": "|！|就能及格|的优势|才过关|上下浮动|，成绩公布了|就能入围",
        "unit": "錢 貝 钟后 钟多 米高 米厚 钱左右",
        "section": "需求说明第|给条目|本章的|旧平台的版本|本卷编号",
        "action": "别列清楚 类讨论 支继续维护 解看看 配给各组",
        "measure": "仪表读数有|额外用了|误差接近|工程师记下|总耗时|据测量约|差额为",
    },
}


def corpus(split, wanted, *, rating_tables=False):
    rng = random.Random({"train": 60703, "cal": 81477, "dev": 91811}[split])
    bank = BANKS[split]

    def pick(key):
        value = bank[key]
        return rng.choice(value.split("|") if "|" in value else value.split())

    def gap():
        return rng.choice(("", "", "", " "))

    def number():
        return spoken(rng.randint(1, 69))

    def time_span():
        h = rng.randrange(24)
        m = rng.randrange(1, 10) if rng.random() < .35 else rng.randrange(60)
        hour = "两" if h == 2 and rng.random() < 0.5 else spoken(h)
        minute = ("零" if 0 < m < 10 and rng.random() < 0.6 else "") + spoken(m)
        return hour + "点" + minute + "分"

    def generate(family):
        brand = pick("brand")
        lead, tail = pick("lead"), pick("tail")
        n, clock = number(), time_span()
        decimal = spoken(rng.randint(0, 9)) + "点" + spoken(rng.randint(1, 9)) + "分"
        if family == "device":
            return False, True, lead + brand + gap(), n, gap() + pick("edition") + tail
        if family == "base":
            return False, True, lead + brand + gap(), n, tail
        if family == "series":
            return False, True, pick("series") + gap(), n, gap() + pick("edition") + tail
        if family == "equipment":
            stems, devices, endings = {
                "train": ("金隼 凌云 潮汐 拓野 飞岩 雪狐 飞隼 银帆 建木",
                          "扫描仪 控制器 接收机 测距仪 服务器 机身 电机 镜头 显微镜 录音机",
                          "调换好了|正在试用|已经断电|返厂检查|，测量稳定"),
                "cal": ("玄鸟 赤松 银鲤 轻舟", "记录仪 光谱仪 遥控器 计算机", "本月交付|有备件"),
                "dev": ("新鹤 冰泉 松柏 龙雀", "分析仪 机器人 音箱 解码器", "准备开箱|首次运行"),
            }[split]
            left = lead + rng.choice(stems.split())
            right = rng.choice(("", "型", "号", "代")) + rng.choice(devices.split()) + rng.choice(endings.split("|"))
            return False, True, left, n, right
        if family == "quantity":
            return False, False, pick("plainlead") + pick("fruit") + gap(), n, gap() + pick("qty")
        if family == "ordinary":
            return False, False, pick("plainlead"), n, pick("plain")
        if family == "proper":
            return False, False, pick("plainlead") + pick("titles"), n, pick("roles")
        if family == "homonym":
            return False, False, pick("titles") + pick("homonym"), n, pick("story")
        if family == "idiom":
            num, rest = pick("idioms").split("/")
            return False, False, pick("plainlead"), num, rest + rng.choice(("。", "这句话", "的典故", ""))
        if family == "nearby":
            return False, False, brand + "的" + pick("plainlead"), n, pick("plain")
        if family == "edition_count":
            return False, False, pick("plainlead"), n, pick("plain") + gap() + pick("edition")
        if family == "time":
            return True, True, pick("times"), clock, pick("events")
        if family == "clock_conflict":
            lead, tail = {
                "train": ("评分会安排在|成绩公布时间是|扣分申诉改在|评委请在|颁奖延至|考分查询定于|评委必须赶在|降分申请截至|积分榜从", "公开分数|开始评分|到场|见面|揭晓|开放申诉|开门|交表"),
                "cal": ("裁判明天|加分答疑定在|补考会于", "开放|公布结果|开讲"),
                "dev": ("评审会推迟到|分数复查会在|请裁判于", "再核对|恢复受理|线上碰头"),
            }[split]
            return True, True, rng.choice(lead.split("|")), clock, rng.choice(tail.split("|"))
        if family == "score_conflict":
            return True, False, pick("times") + pick("scale"), decimal, pick("scoretail")
        if family == "score_before_event":
            suffix = {
                "train": "才能登机训练|才允许出发|之后才能开课|就能参加集合|才准入场",
                "cal": "才可以报到|才能开班|方可参加签到",
                "dev": "才具备入场资格|才可参加首班训练|才能进入发车训练",
            }[split]
            return True, False, pick("scale"), decimal, rng.choice(suffix.split("|"))
        if family == "score_threshold":
            # Points buy admission to an activity; an adjacent timetable verb
            # alone is insufficient. Separate source wording across the splits.
            leads, acts = {
                "train": ("凭学分攒够|本课程修到|会员集齐|技能测试考到", "入场参加体验|签到领证|上课才给学分|集合领奖"),
                "cal": ("入营测验达到|体验券要凑够|实训必须修满|会员要累积够", "报到领取器材|登机实训|进站体验|入场领券"),
                "dev": ("团体券需累到|报名条件是修够|学员测试至少考到", "签到取钥匙|登机参观|进站跟车|入场旁听"),
            }[split]
            return True, False, rng.choice(leads.split("|")), decimal, rng.choice(acts.split("|"))
        if family == "score_period":
            # Ratings tabulated by session. The adjacent daypart is genuine.
            leads, outcomes = {
                "train": ("服务按班次打星，早上|报一下今天的满意度，下午|每场观感以十星登记，晚上",
                          "登在表格里|列为乙档|留作参考|是本场纪录"),
                "cal": ("顾客给每个时段打星，上午|把各场的口碑写进台账，中午|表现依场次列在表上，夜里",
                        "填在首栏|排在末位|以此记档|获铜章"),
                "dev": ("分场统计十星口碑，午后|各场体验打星，早晨|来宾按场次报满意度，傍晚",
                        "记在次栏|列为丙档|刚够银标|算当日最高"),
            }[split]
            return True, False, rng.choice(leads.split("|")), decimal, rng.choice(outcomes.split("|"))
        if family == "score":
            return True, False, pick("scale"), decimal, pick("scoretail")
        if family == "measure":
            span = decimal if rng.random() < .85 else clock
            return True, False, pick("measure"), span, pick("unit")
        if family == "section":
            return True, False, pick("section"), decimal, pick("action")
        raise ValueError(family)

    # Allocate balanced semantic strata. Idioms are fixed lexical examples and
    # have a smaller finite inventory; sample each natural variant at most once.
    challenges = "score_threshold score_period " if rating_tables else ""
    families = ("device base series equipment quantity ordinary proper homonym nearby edition_count "
                "time time clock_conflict score score_conflict score_before_event "
                + challenges + "measure section").split()
    seen = {}
    def add(family):
        row = Row(family, *generate(family))
        key = row.text.lower().replace(" ", "")
        if any(s in key for s in RESERVED):
            return
        if key in seen:
            previous = seen[key]
            if (row.clock, row.positive) != (previous.clock, previous.positive):
                raise ValueError(f"Conflicting duplicate annotation: {row.text}")
            return
        seen[key] = row

    for _ in range(wanted // 18):
        add("idiom")
    while len(seen) < wanted:
        add(rng.choice(families))
    rows = list(seen.values())
    rng.shuffle(rows)
    return rows
