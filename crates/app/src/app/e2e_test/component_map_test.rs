//! Tools > Component Map: read, gone through and left for a source.

use fg_i18n::t;

use super::common_test::E2e;

/// Ten beans that nothing needs.
const MANY: &str = "package a;
@Configuration class Beans {
    @Bean M0 m0() { return null; } @Bean M1 m1() { return null; } @Bean M2 m2() { return null; }
    @Bean M3 m3() { return null; } @Bean M4 m4() { return null; } @Bean M5 m5() { return null; }
    @Bean M6 m6() { return null; } @Bean M7 m7() { return null; } @Bean M8 m8() { return null; }
    @Bean M9 m9() { return null; }
}
";

#[test]
fn a_component_is_picked_in_the_graph_and_its_source_opened() {
    let mut app = E2e::launch(&[
        ("Store.java", "package a;\n@Repository public class Store {}\n"),
        ("Orders.java", "package a;\n@Service class Orders { Orders(Store store) {} }\n"),
        ("Web.java", "package a;\n@RestController class Web { Web(Orders orders) {} }\n"),
        ("Many.java", MANY),
    ]);
    app.click_tree("Web.java");

    app.menu(t().menu.tools, t().palettes.component_map);
    assert!(app.wait_for_containing("web  @RestController"));
    assert!(app.shows("web"), "the open file's is the one picked");
    assert!(app.shows_containing("m0  @Bean") && app.shows_containing("m9  @Bean"), "the list has the dialog's height");
    app.click("orders");
    assert!(app.shows("store"), "two steps are shown, now from there");
    app.click(t().palettes.open_source);

    assert_eq!(app.active_tab_name().as_deref(), Some("Orders.java"));
    let caret = app.active_tab_text().find("Orders").unwrap();
    assert_eq!(app.active_selection(), caret..caret);
}
