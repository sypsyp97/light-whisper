"""Synthetic contrasts for abstaining on grammatical uses of numbers."""

from itertools import product

from corpus import HOUR, INTEGER, KEEP, NUMBER, POINT_FEN, TIME, spoken


# Disjoint literal frames by split. The same nouns, scores and clock values
# appear with contrasting labels within each split to discourage suffix shortcuts.
FRAMES = {
    "train": {
        "noun": "辆马车 封回信 幅油画 颗纽扣 袋大米 把铜锁 架风筝 种邮票 段绸布 辆单车 盏油灯 面镜子 口木箱 支铅笔 张照片 本画册 个木牌 套茶具 件外套 辆推车 桶清水 根绳子 束鲜花 盆兰花",
        "indef": "附近恰巧有|他想起|我见过|门口放着|路旁摆着|我发现|那儿有|后来瞧见|夜里梦见|有人提到|印象中有|墙上画着|故事里有|眼前浮现|原来这里有",
        "count": "盘点结果只剩|库存总计|核实数量为|只剩|总共只存|合计|恰好|请把总数记为|统计表列了|核算为|确认仅有|一共|最后还剩|数量是|精确清点有|逐件盘点|实地清点|最终统计|盘点|共计|清点|库存为|点数结果是|确认还剩|清点出|只数到",
        "verb": "敲 闻 走 看 测 试 挑 读 等 尝 按 拍 抖 想 问 讲 理 对 写 练 搜 拉 踩 翻 推 捏",
        "degree": "挪动|麻烦朝右移|声音调低|往外推|往左让|把画面缩小|油门松|锅盖抬高|请再剪短|字迹再清晰|动作缓|再靠里|再往后退|位置靠边|语气平和|请再拧紧",
        "degree_end": "|就行|就够了|比较好|才看得清|再开门|再出发|，谢谢|也没关系|会舒服些|免得挡路",
        "clock": "列车安排在|值班交接从|夜班约在|会议定为|登记发车时间为|闹钟定在|打分环节改在|现在时刻是|下一班车是|评委定在|午后|凌晨|早上|碰头时间是|车到站是|检查预约在",
        "event": "|出发|切换班次|关门|进站|发车|开始计分|公布积分|叫我起床|下车|前报到|，请别迟到",
        "grade": "车站服务评分为|本趟车准点率折合|换算出来的得分是|裁判打了|节目口碑只值|积分排名只差|早班司机的平均分为|考核拿到|按评分标准只能给|当日测评得|评星结果|答题得分为|这套曲目我给",
        "grade_end": "|才算过关|比上次高|进决赛|就及格了|才准入场|才能登车|达标|只是基础分|属于良好",
    },
    "cal": {
        "noun": "辆货车 首歌 台相机 盒糖果 棵柳树 包饼干 片树叶 只风筝 句留言 条小狗",
        "indef": "照片中有|当时好像有|朋友提起|我偶然看到|邻居好像有",
        "count": "仓储清点仅有|表格总数填|核对后余下|本批总计|清点时正好有|逐箱清点",
        "verb": "晾 拿 伸 扶 夹 换 摸 擦",
        "degree": "把椅子拖远|屏幕调暗|烤箱再热|把窗帘拉开|往后撤|音量放小",
        "degree_end": "|更好看|就够用|再集合|方便坐下|免得碰头",
        "clock": "入库定于|请在上午|轮渡开行时间为|钟面显示为|成绩复核安排在",
        "event": "|送货|开考|关闸|驶离码头|登记分数",
        "grade": "航站楼满意度是|答卷合计得|音乐评比打了|最后评分有|平均考到",
        "grade_end": "|才录取|是个人纪录|可以晋级|才允许上车",
    },
    "dev": {
        "noun": "艘帆船 张纸条 把雨伞 滴墨水 朵白花 块石头 只旧箱子 家旧书店 匹小马 扇彩窗",
        "indef": "路旁偶然看见|童年记得有|她提到过|远处隐约有|昨天听说有",
        "count": "复查库存只余|实物盘点共|此次计数结果为|账面合计还有|复核数量仅有|期末重新盘点",
        "verb": "抬 转 刷 让 改 伸 搓 搬",
        "degree": "桌腿再垫高|朝里面挪|旋钮拧松|把水烧热|语速放缓|扶手压低",
        "degree_end": "|比较合适|会更稳|才能起步|之后再关门|以免烫伤",
        "clock": "渡船班次定在|叫醒服务约在|午间的表上写着|比赛评分延至|站台广播报时",
        "event": "|解散|检票|离站|启航|开放评奖",
        "grade": "售票服务被评了|评测折算总分为|该组选手得|场次评价仅得|我的答卷计",
        "grade_end": "|刚好入围|算是中等|方可登船|有进步",
    },
}


def contrast_rows(split):
    bank = FRAMES[split]
    rows = []
    for key, action in (("indef", KEEP), ("count", NUMBER)):
        for pre, noun in product(bank[key].split("|"), bank["noun"].split()):
            rows.append((pre, "一", noun, INTEGER, action))
            rows.append((pre, "三", noun, INTEGER, NUMBER))
            rows.append((pre, "一", noun[0], INTEGER, action))
    for verb in bank["verb"].split():
        for l, r in (("请", ""), ("不妨", "再说"), ("先", "行不行")):
            rows.append((l + verb, "一", verb + r, INTEGER, KEEP))
    for pre, tail in product(bank["degree"].split("|"), bank["degree_end"].split("|")):
        rows.append((pre, "一点", tail, HOUR, KEEP))
    for pre, tail in product(bank["clock"].split("|"), bank["event"].split("|")):
        rows.append((pre, "一点", tail, HOUR, TIME))
    for label, before, after in ((TIME, "clock", "event"), (NUMBER, "grade", "grade_end")):
        for i, (pre, tail) in enumerate(product(bank[before].split("|"), bank[after].split("|"))):
            for delta in range(3):
                n = spoken(1 + (i + delta * 3) % 9) + "点" + spoken(1 + (3 * i + delta) % 9) + "分"
                rows.append((pre, n, tail, POINT_FEN, label))
    return rows
