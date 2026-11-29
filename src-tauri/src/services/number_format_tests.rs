use super::number_format::format_numbers;

#[test]
fn explicit_dictation_numbers() {
    for (input, expected) in [
        ("现在有九十九个", "现在有99个"),
        ("权重一共有四千零九十六个", "权重一共有4096个"),
        ("今天六点出发", "今天6点出发"),
        ("我考试拿了一百分", "我考试拿了100分"),
        ("苹果十三 Pro Max", "苹果13 Pro Max"),
        ("九点二十五分", "9:25"),
        ("他给了六点七分。", "他给了6.7分。"),
        ("闹钟设在六点零七分。", "闹钟设在6:07。"),
        ("闹钟设在六点七分。", "闹钟设在6:07。"),
        ("标重一点五 KG。", "标重1.5 KG。"),
    ] {
        assert_eq!(format_numbers(input), expected, "{input}");
        assert_eq!(format_numbers(expected), expected, "{expected}");
    }
}

#[test]
fn preserve_untouched_dictation() {
    for input in [
        "十二生肖",
        "三心二意",
        "食物 / 失误 / 实务",
        "  GPU_v2 😀\r\n",
        "有十百个。",
        "两点点三 KG",
        "",
    ] {
        assert_eq!(format_numbers(input), input);
    }
}

#[test]
fn mixed_paragraph_preserves_layout_and_handles_every_edit() {
    let source = "  今天六点出发，九点二十五分买了苹果十三 Pro Max。\n现在有九十九个，权重一共有四千零九十六个；我考试拿了一百分。十二生肖、三心二意。  ";
    let expected = "  今天6点出发，9:25买了苹果13 Pro Max。\n现在有99个，权重一共有4096个；我考试拿了100分。十二生肖、三心二意。  ";
    let source = source.repeat(80);
    let expected = expected.repeat(80);
    assert_eq!(format_numbers(&source), expected);
    assert_eq!(format_numbers(&expected), expected);
}

#[test]
fn malformed_mixed_expressions_are_atomic() {
    for input in [
        "编号一二３",
        "编号３一二",
        "编号一二．五",
        "编号一二.五",
        "编号五．一二",
        "编号五.一二",
        "编号三分之一",
        "编号一百分之二十",
    ] {
        assert_eq!(format_numbers(input), input, "{input}");
    }
    assert_eq!(format_numbers("编号一二."), "编号12.");
}

#[test]
fn formatting_two_nearby_numbers_is_stable_after_one_pass() {
    let raw = "现在有九十九个；重一点五 KG";
    let first = format_numbers(raw);
    assert_eq!(format_numbers(&first), first);
    assert_eq!(first, "现在有99个；重1.5 KG");
}

#[test]
fn explicit_digit_sequences_preserve_zeros_and_clock_bounds() {
    for (input, expected) in [
        ("档案标注二〇二四年。", "档案标注2024年。"),
        ("工号〇幺二七", "工号0127"),
        ("编号二十五", "编号25"),
        ("编号一二3", "编号一二3"),
        ("编号3一二", "编号3一二"),
        ("编号三.2", "编号三.2"),
        ("编号2.三", "编号2.三"),
        ("编号六点七分之一", "编号六点七分之一"),
        ("有一千二个", "有一千二个"),
        ("大约二三个", "大约二三个"),
        ("请在二十五点出发", "请在二十五点出发"),
        ("闹钟设在二十五点零七分。", "闹钟设在二十五点零七分。"),
        ("请在六点六十一分到场。", "请在六点六十一分到场。"),
    ] {
        assert_eq!(format_numbers(input), expected, "{input}");
    }
}

#[test]
fn spoken_quarter_hours_preserve_the_time() {
    for (input, expected) in [
        ("今天下午三点一刻集合", "今天下午3:15集合"),
        ("十二点三刻", "12:45"),
        ("三点二刻", "3:30"),
    ] {
        assert_eq!(format_numbers(input), expected, "{input}");
    }
}

#[test]
fn numeral_words_and_proper_names_remain_intact() {
    for input in [
        "我们周一去看三国演义。",
        "对牛弹琴和五十步笑百步",
        "我们去十一学校开会",
    ] {
        assert_eq!(format_numbers(input), input);
    }
}

#[test]
fn contextual_clock_without_minute_suffix_differs_from_decimal_measurement() {
    assert_eq!(
        format_numbers("距离三点零五还有几分钟。"),
        "距离3:05还有几分钟。"
    );
    assert_eq!(format_numbers("绳长三点零五米。"), "绳长3.05米。");
}

#[test]
fn grammatical_one_and_lexical_zero_preserve_meaning() {
    for (input, expected) in [
        ("请再试一次。", "请再试一次。"),
        ("麻烦帮我找一份。", "麻烦帮我找一份。"),
        ("我顺路买一个。", "我顺路买一个。"),
        ("库存剩下一个。", "库存剩下1个。"),
        ("计数为一次。", "计数为1次。"),
        ("箱底散落着零件。", "箱底散落着零件。"),
        ("这题得了零分。", "这题得了0分。"),
        ("明天早一点，后天晚一点。", "明天早一点，后天晚一点。"),
        ("凌晨一点停电。", "凌晨1点停电。"),
    ] {
        assert_eq!(format_numbers(input), expected, "{input}");
    }
}

#[test]
fn distinguish_spoken_phrases_from_explicit_numbers() {
    let mut failures = Vec::new();
    for (input, expected) in [
        ("他急着挪一点。", "他急着挪一点。"),
        ("给柜子留一点空间。", "给柜子留一点空间。"),
        ("我们提前一点到。", "我们提前一点到。"),
        ("师傅递来一把卷尺。", "师傅递来一把卷尺。"),
        ("他推来一辆推车。", "他推来一辆推车。"),
        ("请把说明读一遍。", "请把说明读一遍。"),
        ("凌晨一点开始值班。", "凌晨1点开始值班。"),
        ("库存盘点一把。", "库存盘点1把。"),
        ("共计一辆。", "共计1辆。"),
        ("评委给了六点七分。", "评委给了6.7分。"),
    ] {
        let first = format_numbers(input);
        if first != expected || format_numbers(&first) != first {
            failures.push((input, first, expected));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn a_time_word_or_space_does_not_establish_a_number() {
    let mut failures = Vec::new();
    for (input, expected) in [
        ("今晚一点消息都没有", "今晚一点消息都没有"),
        ("我下午一点食欲也没有", "我下午一点食欲也没有"),
        ("今晚一点到站", "今晚1点到站"),
        ("帮我买一 辆车", "帮我买一 辆车"),
        ("请给我一 把尺子", "请给我一 把尺子"),
        ("库存盘点一 把", "库存盘点1 把"),
    ] {
        let first = format_numbers(input);
        if first != expected || format_numbers(&first) != first {
            failures.push((input, first, expected));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn a_following_event_requires_time_context_for_decimal_to_clock_conversion() {
    for (input, expected) in [
        ("温度从三点五开始上升", "温度从3.5开始上升"),
        ("评分从六点七开始下降", "评分从6.7开始下降"),
        ("课程今天下午三点零五开始", "课程今天下午3:05开始"),
        ("距离四点零八还有几分钟", "距离4:08还有几分钟"),
    ] {
        assert_eq!(format_numbers(input), expected, "{input}");
        assert_eq!(format_numbers(expected), expected, "{expected}");
    }
}
