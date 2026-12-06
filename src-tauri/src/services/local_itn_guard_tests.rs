use super::local_itn_guard::accepts;

#[test]
fn accepts_verbatim_even_when_no_rewrite_can_be_proven() {
    for source in ["", "  \n来 两遍？\t", "一点也不奇怪。"] {
        assert!(accepts(source, source), "{source:?}");
    }
}

#[test]
fn rejects_changed_or_omitted_literals_at_any_boundary() {
    for (source, candidate) in [
        ("由于此次地震没有达到6.5级。", "此次地震没有达到6.5级。"),
        ("六月一号不是两门final吗？", "6月1号是2门final吗？"),
        ("一百元纸币。", "100元纸币"),
        (" 六月 一号\n", "6月 1号\n"),
        (" 六月 一号\n", " 6月1号\n"),
        (" 六月 一号\n", " 6月 1号"),
        ("一直在等。", "1直在等。"),
        ("统一意见", "统1意见"),
        ("我一向如此", "我1向如此"),
    ] {
        assert!(!accepts(source, candidate), "{source:?} => {candidate:?}");
    }
}

#[test]
fn checks_the_value_and_period_of_each_endpoint() {
    let source = "山区夏令时晚上十点到十一点之间，院子里的犯人们引发了一场火灾。";
    for (range, expected) in [
        ("22:00到23:00", true),
        ("晚上10点到11点", true),
        ("22:00到11:00", false),
        ("10:00到23:00", false),
        ("22:00到23:01", false),
    ] {
        let candidate = source.replace("晚上十点到十一点", range);
        assert_eq!(accepts(source, &candidate), expected, "{candidate}");
    }
}

#[test]
fn accepts_only_source_backed_number_choices() {
    for (source, candidate, expected) in [
        ("六月一号不是两门final吗？", "6月1号不是2门final吗？", true),
        (" 六月 一号\n", " 6月 1号\n", true),
        ("我十分感谢。", "我10分感谢。", false),
        ("劲头十足", "劲头10足", false),
        ("等十分钟", "等10分钟", true),
        ("罗斯福十", "罗斯福10", true),
        ("九十除以三", "90÷3", true),
        ("九十除以三", "90÷4", false),
        ("奥迪Q五", "奥迪Q5", true),
        ("奥迪Q五", "奥迪Q6", false),
        ("六英寸", "6英寸", true),
        ("六英寸", "7英寸", false),
        ("三比二", "3比2", true),
        ("三比二", "3比1", false),
        ("一百元和五元", "一百元和5元", true),
        ("一百元和五元", "100元和6元", false),
        ("流量的百分之二十。", "流量的20%。", true),
        ("流量的百分之二十。", "流量的2%。", false),
        ("QQ号零一二三", "QQ 0123", true),
        ("举马过河", "车马过河", true),
    ] {
        assert_eq!(
            accepts(source, candidate),
            expected,
            "{source} => {candidate}"
        );
    }
}
