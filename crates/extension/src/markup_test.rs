use super::*;

fn part(before: &str, braces: TagBraces) -> Option<(TagPartKind, &str)> {
    tag_part_at(before, braces, |_| true).map(|part| (part.kind, &before[part.start..]))
}

#[test]
fn each_part_of_a_start_tag_is_told_from_the_others() {
    use TagPartKind::*;
    for (before, expected) in [
        ("<", Some((TagName, ""))),
        ("a <my-el", Some((TagName, "my-el"))),
        ("<a hre", Some((Attribute, "hre"))),
        ("<a href=x aria-", Some((Attribute, "aria-"))),
        ("<a href=", Some((BareValue, ""))),
        ("<a href=\"", Some((QuotedValue, ""))),
        ("<a class='b > c-d", Some((QuotedValue, "c-d"))),
        ("<a href=\"x\"", None),
        ("<br/", None),
        ("<a>b", None),
        ("</a", None),
        ("a < b", None),
        ("", None),
    ] {
        assert_eq!(part(before, TagBraces::Text), expected, "{before}");
    }
}

#[test]
fn the_code_of_an_attribute_is_passed_over_and_is_no_part_of_the_tag() {
    use TagPartKind::*;
    for (before, expected) in [
        ("<a on={() => { b > '}' }} cl", Some((Attribute, "cl"))),
        ("<a on={() => `${b}}`} cl", Some((Attribute, "cl"))),
        ("<a icon={<b/>} cl", Some((Attribute, "cl"))),
        ("<a icon={<b>don't</b>} cl", Some((Attribute, "cl"))),
        ("<a icon={<b cl", Some((Attribute, "cl"))),
        ("<a {...rest}", None),
        ("<a on={fo", None),
        ("<a on={a > b", None),
    ] {
        assert_eq!(part(before, TagBraces::Code), expected, "{before}");
    }
}

#[test]
fn a_brace_within_quotes_is_code_only_where_the_language_says_so() {
    use TagPartKind::*;
    let before = "<a class=\"b {c ? \"d\" : ''} e";
    assert_eq!(part(before, TagBraces::CodeInQuotes), Some((QuotedValue, "e")));
    assert_eq!(part("<a class=\"b {c", TagBraces::CodeInQuotes), None);
    assert_eq!(part("<a class=\"b {c", TagBraces::Code), Some((QuotedValue, "{c")));
}

#[test]
fn a_less_than_opens_no_tag_and_a_tag_is_not_looked_for_far_away() {
    assert_eq!(tag_part_at("a <b", TagBraces::Code, |_| false), None);
    let far = format!("<a title=\"\u{1F98A}{}", "\u{1F98A}".repeat(2000));
    assert_eq!(part(&far, TagBraces::Text), None);
}

#[test]
fn what_is_typed_of_an_end_takes_the_paired_character_and_the_end_already_there() {
    let ended = |marked: &str| {
        let byte = marked.find('|').unwrap();
        let mut source = marked.replacen('|', "", 1);
        let close = end_typed(&source, byte - 2..byte, "{/if}", '}');
        source.replace_range(close.range, &close.text);
        source.insert(close.caret, '|');
        source
    };
    assert_eq!(ended("a{/|"), "a{/if}|");
    assert_eq!(ended("a{/|}b"), "a{/if}|b");
    assert_eq!(ended("a{/|}{/if}b"), "a{/if}|b");
    assert_eq!(ended("a{/|{/if}"), "a{/if}|");
    assert_eq!(ended("a{/|\u{1F98A}"), "a{/if}|\u{1F98A}");
}
