use super::*;

#[test]
fn token_numbers_parse_with_suffixes_and_spaces() {
    assert_eq!(parse_tokens("2 000 000"), Some(2_000_000));
    assert_eq!(parse_tokens("400k"), Some(400_000));
    assert_eq!(parse_tokens("2.5M"), Some(2_500_000));
    assert_eq!(parse_tokens("80_000"), Some(80_000));
    assert_eq!(parse_tokens("80,000"), Some(80_000));
    assert_eq!(parse_tokens(""), None);
    assert_eq!(parse_tokens("abc"), None);
    assert_eq!(parse_tokens("0"), None);
    assert_eq!(parse_tokens("-5"), None);
}

#[test]
fn pct_numbers_parse_in_range() {
    assert_eq!(parse_pct("80"), Some(80));
    assert_eq!(parse_pct("90%"), Some(90));
    assert_eq!(parse_pct("100"), Some(100));
    assert_eq!(parse_pct("0"), None);
    assert_eq!(parse_pct("101"), None);
}

#[test]
fn digits_are_grouped_by_three() {
    assert_eq!(group_digits(2_000_000), "2 000 000");
    assert_eq!(group_digits(400_000), "400 000");
    assert_eq!(group_digits(999), "999");
    assert_eq!(parse_tokens(&group_digits(1_234_567)), Some(1_234_567));
}
