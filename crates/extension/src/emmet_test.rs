use super::*;

fn html(abbreviation: &str) -> String {
    expand(abbreviation, MarkupStyle::Html, None, &|_| true).unwrap_or_else(|| panic!("{abbreviation} is one")).0
}

fn jsx(abbreviation: &str) -> String {
    expand(abbreviation, MarkupStyle::Jsx, None, &|_| true).unwrap_or_else(|| panic!("{abbreviation} is one")).0
}

/// Each expected text is what Emmet 2 writes, its tab stops reduced to the first.
#[test]
fn operators_nest_repeat_and_climb() {
    for (abbreviation, expected) in [
        ("div", "<div>${cursor}</div>"),
        ("div.a.b#c", "<div id=\"c\" class=\"a b\">${cursor}</div>"),
        ("ul>li*2", "<ul>\n\t<li>${cursor}</li>\n\t<li></li>\n</ul>"),
        ("ul>li.item$*3", "<ul>\n\t<li class=\"item1\">${cursor}</li>\n\t<li class=\"item2\"></li>\n\t<li class=\"item3\"></li>\n</ul>"),
        ("div>p>span^p", "<div>\n\t<p><span>${cursor}</span></p>\n\t<p></p>\n</div>"),
        ("div+p", "<div>${cursor}</div>\n<p></p>"),
        ("(header>nav)+main", "<header>\n\t<nav>${cursor}</nav>\n</header>\n<main></main>"),
        ("(dt+dd)*2", "<dt>${cursor}</dt>\n<dd></dd>\n<dt></dt>\n<dd></dd>"),
        ("div>(p>a^^^i)+b", "<div>\n\t<p><a href=\"${cursor}\"></a></p>\n\t<i></i>\n\t<b></b>\n</div>"),
        ("p>a", "<p><a href=\"${cursor}\"></a></p>"),
        ("p>i+b+u", "<p>\n\t<i>${cursor}</i>\n\t<b></b>\n\t<u></u>\n</p>"),
    ] {
        assert_eq!(html(abbreviation), expected, "{abbreviation}");
    }
}

#[test]
fn text_attributes_and_numbers_go_in() {
    for (abbreviation, expected) in [
        ("p{Hello $}*2", "<p>Hello 1</p>\n<p>Hello 2</p>${cursor}"),
        ("p>{Click }+a{here}", "<p>Click <a href=\"${cursor}\">here</a></p>"),
        ("p{a \\$5 \\} {b}}", "<p>a $5 } {b}</p>${cursor}"),
        ("td[title=\"Hello world\" colspan=2]", "<td title=\"Hello world\" colspan=\"2\">${cursor}</td>"),
        ("input[disabled]", "<input type=\"text\" disabled>${cursor}"),
        ("i.a$$$*2", "<i class=\"a001\">${cursor}</i><i class=\"a002\"></i>"),
        ("li.a$@-*2", "<li class=\"a2\">${cursor}</li>\n<li class=\"a1\"></li>"),
        ("li.a$@3*2", "<li class=\"a3\">${cursor}</li>\n<li class=\"a4\"></li>"),
    ] {
        assert_eq!(html(abbreviation), expected, "{abbreviation}");
    }
}

#[test]
fn a_name_left_out_is_implied_by_what_it_is_in() {
    for (abbreviation, expected) in [
        (".box", "<div class=\"box\">${cursor}</div>"),
        ("ul>.item", "<ul>\n\t<li class=\"item\">${cursor}</li>\n</ul>"),
        ("em>.x", "<em><span class=\"x\">${cursor}</span></em>"),
        ("table>.row>.cell", "<table>\n\t<tr class=\"row\">\n\t\t<td class=\"cell\">${cursor}</td>\n\t</tr>\n</table>"),
    ] {
        assert_eq!(html(abbreviation), expected, "{abbreviation}");
    }
    let in_a_list = expand(".item", MarkupStyle::Html, Some("ul"), &|_| true).unwrap().0;
    assert_eq!(in_a_list, "<li class=\"item\">${cursor}</li>");
}

#[test]
fn snippets_bring_their_attributes_and_children() {
    for (abbreviation, expected) in [
        ("img", "<img src=\"${cursor}\" alt=\"\">"),
        ("a[href=/x]", "<a href=\"/x\">${cursor}</a>"),
        ("a.btn", "<a href=\"${cursor}\" class=\"btn\"></a>"),
        ("input:email", "<input type=\"email\" name=\"${cursor}\" id=\"\">"),
        ("btn:s{Go}", "<button type=\"submit\">Go</button>${cursor}"),
        ("ul+", "<ul>\n\t<li>${cursor}</li>\n</ul>"),
        ("br/", "<br>${cursor}"),
        ("link:css", "<link rel=\"stylesheet\" href=\"style.css\">${cursor}"),
    ] {
        assert_eq!(html(abbreviation), expected, "{abbreviation}");
    }
    assert!(html("!").starts_with("<!DOCTYPE html>\n<html lang=\"en\">"));
}

#[test]
fn lorem_is_text_or_elements_of_it() {
    assert_eq!(html("p>lorem4"), "<p>Lorem ipsum dolor sit.</p>${cursor}");
    let items = html("ul>lorem3*2");
    assert!(items.starts_with("<ul>\n\t<li>Lorem ipsum dolor.</li>\n\t<li>"), "{items}");
    assert_eq!(html("lorem").split_whitespace().count(), 30);
}

#[test]
fn jsx_and_svelte_are_spelled_their_own_way() {
    assert_eq!(jsx("label.a[tabindex=1]"), "<label htmlFor=\"${cursor}\" tabIndex=\"1\" className=\"a\"></label>");
    assert_eq!(jsx("img"), "<img src=\"${cursor}\" alt=\"\" />");
    assert_eq!(jsx("Menu.Item.big"), "<Menu.Item className=\"big\">${cursor}</Menu.Item>");
    assert_eq!(jsx("Card/"), "<Card />${cursor}");
    assert_eq!(jsx("button[onClick={() => save({a: 1})}]"), "<button onClick={() => save({a: 1})}>${cursor}</button>");
    let svelte = expand("Card[item={item}]>br", MarkupStyle::Svelte, None, &|_| true).unwrap().0;
    assert_eq!(svelte, "<Card item={item}><br></Card>${cursor}");
}

#[test]
fn what_is_more_likely_text_is_no_abbreviation() {
    for text in [
        "", "word", "Order", "foo.bar", "see.this", "ul>", "ul>li*", "li*0", "a b", "p{open", "p[open", "(p", "p)", "p>>a", "{text}",
        "a..b", "div.", "e.g.", "5", "-", "http://x", "p*3*3", "li*99999", "/", "p>/", "[note]",
    ] {
        assert_eq!(expand(text, MarkupStyle::Html, None, &|_| true), None, "{text}");
    }
    assert_eq!(expand("foo.bar", MarkupStyle::Jsx, None, &|_| true), None);
    assert_eq!(expand("Mode:", MarkupStyle::Jsx, None, &|_| true), None);
    assert_eq!(expand("X.com", MarkupStyle::Jsx, None, &|_| false), None);
    // As many copies as would fill the memory.
    assert_eq!(expand("(div*1000>p*1000)*1000", MarkupStyle::Html, None, &|_| true), None);
}

#[test]
fn a_name_alone_is_told_apart() {
    assert_eq!(expand("title", MarkupStyle::Html, None, &|_| true).map(|(_, plain)| plain), Some(true));
    assert_eq!(expand("title.x", MarkupStyle::Html, None, &|_| true).map(|(_, plain)| plain), Some(false));
}

#[test]
fn it_starts_at_the_line_or_after_its_tags() {
    assert_eq!(abbreviation_start("    ul>li"), Some(4));
    assert_eq!(abbreviation_start("<div title=\"a > b\">ul>li"), Some(19));
    assert_eq!(abbreviation_start("  <b></b> <Card on={() => x}>p"), Some(29));
    assert_eq!(abbreviation_start("<div class="), None);
    assert_eq!(abbreviation_start("   "), None);
}

#[test]
fn deep_nesting_does_not_overflow() {
    let nested = vec!["b"; 249].join(">");
    assert!(html(&nested).ends_with("</b>"));
    assert_eq!(expand(&"(".repeat(499), MarkupStyle::Html, None, &|_| true), None);
}
