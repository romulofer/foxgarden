use super::*;

#[test]
fn a_name_fits_by_its_start() {
    assert_eq!(match_name("OrderDto", "Ord"), Some(NameMatch::Start));
    assert_eq!(match_name("OrderDto", ""), Some(NameMatch::Start));
    assert_eq!(match_name("OrderDto", "orderd"), Some(NameMatch::StartInAnyCase));
    assert_eq!(match_name("Órgão", "ÓRG"), Some(NameMatch::StartInAnyCase));
    assert_eq!(match_name("Order", "Orders"), None);
    assert_eq!(match_name("customerOrder", "order"), None);
}

#[test]
fn a_name_fits_by_the_starts_of_its_words() {
    for (name, typed) in [
        ("OrderDto", "OrDt"),
        ("OrderDto", "OD"),
        ("NullPointerException", "NPE"),
        ("getOrderById", "gOBI"),
        ("MAX_VALUE", "MV"),
        ("get_user_name", "gUN"),
        ("LRUCache", "LCa"),
        ("HTTPServer", "HSer"),
        ("parseURI", "pURI"),
        ("éclatÓrgão", "éÓr"),
    ] {
        assert_eq!(match_name(name, typed), Some(NameMatch::Words), "{typed} for {name}");
    }
}

#[test]
fn a_name_whose_words_are_all_there_fits_better() {
    for (name, typed) in [("getOrderById", "getById"), ("orderServiceStatus", "oSt"), ("NoOpPasswordEncoder", "NPE"), ("a_big_name", "aN")] {
        assert_eq!(match_name(name, typed), Some(NameMatch::SomeWords), "{typed} for {name}");
    }
    assert_eq!(match_name("orderStatusState", "oSS"), Some(NameMatch::Words));
}

#[test]
fn only_a_capital_skips_letters() {
    for (name, typed) in [
        ("orderDto", "odto"),
        ("openReader", "or"),
        // The first letter is as it is typed.
        ("orderDto", "OrDt"),
        ("OrderDto", "OrDa"),
        ("OrderDto", "ODD"),
        ("OrderDto", "DtoO"),
        // No word starts with this `D`.
        ("OrderID", "OD"),
        ("Order", "OR_"),
        // `E` is a small letter there.
        ("NetPermission", "NPE"),
        ("", "O"),
    ] {
        assert_eq!(match_name(name, typed), None, "{typed} for {name}");
    }
}
