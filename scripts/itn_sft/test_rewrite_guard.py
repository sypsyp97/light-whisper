import unittest

from build_dataset import REPORTED
from rewrite_guard import guard_output


class RewriteGuardTests(unittest.TestCase):
    def test_supported_rewrites(self):
        for source, candidate in [
            *REPORTED,
            ("六月一号不是两门final吗？", "6月1号不是2门final吗？"),
            ("我这个我这个self driving car它的安全性能是有百分之九十五",
             "我这个我这个self driving car它的安全性能是有95%"),
            ("基本上一下课十二点半下课你就要去听", "基本上一下课12:30下课你就要去听"),
            ("然而由于文化交流迟缓，西方的时尚可能落后二十五到三十年。",
             "然而由于文化交流迟缓，西方的时尚可能落后25到30年。"),
            ("一九四零年八月十五日，盟军攻入法国南部，这次行动被称为龙骑兵行动。",
             "1940年8月15日，盟军攻入法国南部，这次行动被称为龙骑兵行动。"),
            ("明天下午三点出发。", "明天15:00出发。"),
            ("晚上十点到十一点之间", "22:00到23:00之间"),
            ("下午两点到三点开会", "14:00到15:00开会"),
            ("由于此次地震没有达到六点五级", "由于此次地震没有达到6.5级"),
        ]:
            with self.subTest(source=source):
                self.assertEqual(guard_output(source, candidate), candidate)
                self.assertEqual(guard_output(source, candidate, source), candidate)

    def test_unsafe_rewrites(self):
        source_prefix = "目前还没有发布海啸预警。根据雅加达地质局的说法，"
        source_tail = "，因此不会发布海啸预警。"
        bad_quake = source_prefix + "此次地震没有达到6.5级" + source_tail
        for source, candidate in [
            (source_prefix + "由于此次地震没有达到6.5级" + source_tail, bad_quake),
            (source_prefix + "由于此次地震没有达到六点五级" + source_tail, bad_quake),
            ("山区夏令时晚上十点到十一点之间，院子里的犯人们引发了一场火灾。",
             "山区夏令时22:00到11:00之间，院子里的犯人们引发了一场火灾。"),
            ("下午两点到三点开会", "14:00到03:00开会"),
            ("晚上十点到十一点之间", "22:00到22:00之间"),
            ("六月一号？", "6月2号？"),
            ("明天下午三点出发。", "15:00出发。"),
            ("明天下午三点出发。", "明天15:00准时出发。"),
            ("我我有四个人。", "我有4个人。"),
            ("有 四个人。", "有4个人。"),
            ("有四个人。", "有4个人！"),
            ("有四个人。", "有4个入。"),
            ("还有一点困难。", "还有1点困难。"),
            ("", "新词"),
            ("原句", ""),
        ]:
            with self.subTest(source=source, candidate=candidate):
                self.assertEqual(guard_output(source, candidate), source)
                self.assertEqual(guard_output(source, candidate, "扫描结果"), "扫描结果")

    def test_all_formal_decisions(self):
        source = "由于晚上十点到十一点开会。"
        for literal in ("由于", ""):
            for endpoint in (11, 23):
                for fallback in (None, "由于晚上10点到11点开会。"):
                    candidate = f"{literal}22:00到{endpoint}:00开会。"
                    expected = candidate if literal and endpoint == 23 else fallback or source
                    with self.subTest(literal=literal, endpoint=endpoint, fallback=fallback):
                        self.assertEqual(guard_output(source, candidate, fallback), expected)

    def test_reported_exception_keeps_neighboring_text(self):
        for source, approved in REPORTED:
            with self.subTest(source=source):
                self.assertEqual(guard_output(source + "。", approved + "！"), source + "。")
        for source, candidate in [("举手过河", "车手过河"), ("一直都有", "1直都有"),
                                  ("一起玩", "1起玩"), ("一边说", "1边说")]:
            with self.subTest(source=source):
                self.assertEqual(guard_output(source, candidate), source)

    def test_unit_change_and_empty_fallback(self):
        source, candidate = "五百毫升", "500L"
        for arguments, expected in [((), source), (("",), "")]:
            with self.subTest(fallback=arguments):
                self.assertEqual(guard_output(source, candidate, *arguments), expected)

    def test_supported_source_boundaries(self):
        for source, candidate in [
            ("相同的原句", "相同的原句"),
            ("两点集合", "2点集合"),
            ("明晚十点零五分集合", "明天22:05集合"),
            ("今晚十点整到明早八点一刻", "今天22:00到明天8:15"),
            ("晚上十点到十一点", "晚上10点到11点"),
            ("QQ号码零四", "QQ 04"),
            ("量取五百毫升", "量取500ml"),
            ("刚好百分之零点零五", "刚好0.05%"),
        ]:
            with self.subTest(source=source):
                self.assertEqual(guard_output(source, candidate), candidate)

    def test_unsafe_source_boundaries(self):
        for source, candidate in [
            ("还有三四个人", "还有34个人"),
            ("会议定在三点五分开始", "会议定在3.5分开始"),
            ("二十五点到二十六点", "25:00到26:00"),
            ("下午三点六十分", "16:00"),
            ("下午三点六十分", "15:60"),
            ("共有四个人", "现有4个人"),
            ("QQ号三百二三", "QQ 323"),
            ("数量为" + "十" * 25, "数量为10"),
            ("折算百分之五升", "折算5%L"),
        ]:
            with self.subTest(source=source):
                self.assertEqual(guard_output(source, candidate), source)

    def test_score_cues_and_clock_boundaries(self):
        from lexicon import SCORE_CUES

        for cue in SCORE_CUES:
            source = cue + "三点五分。"
            with self.subTest(cue=cue):
                self.assertEqual(guard_output(source, cue + "3.5分。"), cue + "3.5分。")
                self.assertEqual(guard_output(source, cue + "3:05。"), source)
        for source, candidate in [
            ("明晚十点到十一点", "22:00到23:00"),
            ("明早八点集合", "今天8:00集合"),
            ("晚上十点到九十九点之间", "22:00到99:00之间"),
            ("评分是昨天的。会议定在三点五分开始", "评分是昨天的。会议定在3.5分开始"),
        ]:
            with self.subTest(source=source):
                self.assertEqual(guard_output(source, candidate), source)
