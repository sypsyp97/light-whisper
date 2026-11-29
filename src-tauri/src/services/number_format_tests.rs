use super::number_format::format_numbers;

#[test]
fn formats_spoken_model_and_clock_in_one_transcript() {
    assert_eq!(
        format_numbers("苹果十三 Pro Max，九点二十五分。"),
        "苹果13 Pro Max，9:25。"
    );
}

#[test]
fn preserves_zodiac_and_already_formatted_text() {
    let input = "十二生肖\t苹果13 Pro Max\n9:25";
    assert_eq!(format_numbers(input), input);
}

#[test]
fn malformed_and_partially_numeric_tokens_stay_verbatim() {
    for input in [
        "苹果零 Pro",
        "苹果零十 Pro",
        "苹果1十三 Pro",
        "苹果十三1 Pro",
        "早上-九点二十五分",
        "早上9九点二十五分",
        "早上九点二十五分3",
        "早上九点二十五分点",
        "早上九点零零五分",
        "早上零十点二十五分",
        "早上十二点六十分",
        "早上二十四点二十五分",
        "早上二十五点二十五分",
        "早上九点十零分",
        "早上九点二十零分",
        "苹果一百十三 Pro",
        "苹果十三点十一",
        "苹果二三 Pro",
        "苹果十一二 Pro",
        "苹果一十二三 Pro",
        "早上十点无分",
    ] {
        assert_eq!(format_numbers(input), input);
    }
}

#[test]
fn distinguishes_a_departure_time_from_a_score_in_the_same_transcript() {
    assert_eq!(
        format_numbers("上轮只得了六点七分，今天那班车是六点七分发车。"),
        "上轮只得了六点七分，今天那班车是6:07发车。"
    );
}

#[test]
fn preserves_a_traditional_star_name_in_an_observation_note() {
    let input = "今晚把望远镜转向参宿四，我想画一张星图。";
    assert_eq!(format_numbers(input), input);
}

#[test]
fn preserves_a_fractional_starting_score() {
    let input = "本次抽查从二点四分起评，再根据材料质量追加。";
    assert_eq!(format_numbers(input), input);
}
