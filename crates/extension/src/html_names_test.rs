use super::*;

#[test]
fn an_element_lists_its_own_attributes_before_those_of_all() {
    let names: Vec<&str> = attributes_of("label").collect();
    assert_eq!(names[0], "for");
    assert!(names.contains(&"class"));
    assert!(!attributes_of("div").any(|name| name == "href"));
    assert!(attributes_of("my-element").any(|name| name == "id"));
}

#[test]
fn the_values_of_type_depend_on_the_element() {
    assert!(values_of("input", "type").contains(&"email"));
    assert_eq!(values_of("button", "type"), ["button", "reset", "submit"]);
    assert!(values_of("a", "target").contains(&"_blank"));
    assert!(values_of("a", "href").is_empty());
}

#[test]
fn jsx_spells_attributes_its_own_way() {
    for (html, jsx) in [
        ("class", "className"),
        ("for", "htmlFor"),
        ("tabindex", "tabIndex"),
        ("onclick", "onClick"),
        ("onmousedown", "onMouseDown"),
        ("aria-label", "aria-label"),
        ("href", "href"),
        ("once", "once"),
    ] {
        assert_eq!(in_jsx(html), jsx);
    }
}

#[test]
fn every_name_is_listed_once() {
    for names in [TAGS, SVG_TAGS, VOID_TAGS, BOOLEANS, GLOBAL_ATTRIBUTES] {
        let mut seen = std::collections::HashSet::new();
        assert!(names.iter().all(|name| seen.insert(name)));
    }
    assert!(ATTRIBUTES.iter().all(|(tag, _)| is_tag(tag) || *tag == "param"));
    assert_eq!(ENTITIES.len(), 253);
}
