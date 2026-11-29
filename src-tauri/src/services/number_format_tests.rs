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
        "苹果零 Pro", "苹果零十 Pro", "苹果1十三 Pro", "苹果十三1 Pro",
        "早上-九点二十五分", "早上9九点二十五分", "早上九点二十五分3",
        "早上九点二十五分点", "早上九点零零五分", "早上零十点二十五分",
        "早上十二点六十分", "早上二十四点二十五分", "早上二十五点二十五分",
        "早上九点十零分", "早上九点二十零分", "苹果一百十三 Pro",
        "苹果十三点十一", "苹果二三 Pro", "苹果十一二 Pro", "苹果一十二三 Pro", "早上十点无分",
    ] {
        assert_eq!(format_numbers(input), input);
    }
}
