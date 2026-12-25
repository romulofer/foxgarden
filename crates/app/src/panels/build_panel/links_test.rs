use super::links;

fn found(text: &str) -> Vec<&str> {
    links(text).into_iter().map(|range| &text[range]).collect()
}

#[test]
fn the_addresses_servers_print_are_found() {
    assert_eq!(found("  \u{279c}  Local:   http://localhost:5173/"), ["http://localhost:5173/"]);
    assert_eq!(found("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ..."), ["http://0.0.0.0:8000/"]);
    assert_eq!(found("Listening at http://[::1]:8080."), ["http://[::1]:8080"]);
    assert_eq!(found("[http://a.test]"), ["http://a.test"]);
    assert_eq!(found("\u{1b}[36mhttp://localhost:3000\u{1b}[39m"), ["http://localhost:3000"]);
}

#[test]
fn a_line_may_hold_several_and_keeps_what_belongs_to_one() {
    assert_eq!(
        found("see https://a.test/x_(y)?q=1#z, or http://b.test; \"https://c.test\""),
        ["https://a.test/x_(y)?q=1#z", "http://b.test", "https://c.test"]
    );
}

#[test]
fn a_scheme_alone_or_another_one_is_no_link() {
    assert!(found("http:// https://. file:///etc/passwd ftp://a.test localhost:80").is_empty());
}
