//! The completion popup: what opens it, what it offers, and what accepting
//! (or dismissing) one does to the buffer.

use super::common_test::E2e;

/// A class with one long, distinctive identifier already in it — the word
/// completion candidate every test here types a prefix of.
const WORDS_JAVA: &str = "class Words {\n    int inventoryCount = 0;\n}\n";

/// Char offset of the empty line the tests type on, just after the field.
fn body_offset() -> usize {
    "class Words {\n    int inventoryCount = 0;\n".chars().count()
}

#[test]
fn typing_a_prefix_offers_a_word_already_in_the_file() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(body_offset(), "    invent");

    assert!(
        app.shows_containing("inventoryCount"),
        "an identifier already in the buffer must be offered as a completion"
    );
}

#[test]
fn accepting_a_completion_inserts_the_whole_word() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(body_offset(), "    invent");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(
        app.active_tab_text().contains("    inventoryCount"),
        "Enter must complete the prefix, not just insert a newline: {}",
        app.active_tab_text()
    );
    assert!(!app.shows_containing("inventoryCount\n"), "and close the popup");
}

#[test]
fn escape_dismisses_the_popup_and_leaves_what_was_typed() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(body_offset(), "    invent");
    app.press(egui::Modifiers::NONE, egui::Key::Escape);

    assert_eq!(
        app.active_tab_text(),
        "class Words {\n    int inventoryCount = 0;\n    invent}\n",
        "dismissing must leave the prefix exactly as typed, uncompleted"
    );
    assert!(
        !app.shows_containing("inventoryCount = 0"),
        "and the popup must be gone"
    );
}

#[test]
fn ctrl_space_opens_the_popup_with_no_prefix_typed() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(body_offset(), "    ");
    app.press(egui::Modifiers::COMMAND, egui::Key::Space);
    assert!(app.completion_popup_rect().is_some(), "Ctrl+Space must open the popup with nothing typed yet");

    // One letter opens none by itself, and brings the word among the rows in sight.
    app.type_text("i");
    assert!(app.shows_containing("inventoryCount"), "it must offer the file's identifiers");
}

#[test]
fn a_java_keyword_is_offered_too() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(body_offset(), "    priv");

    assert!(
        app.shows_containing("private"),
        "keywords are candidates alongside identifiers"
    );
}

#[test]
fn a_long_list_near_the_bottom_opens_above_the_typed_line_instead_of_over_it() {
    // 30 fields that all match "word", then the line typed on, near the
    // bottom of the 800-point window: the popup has no room below it.
    let mut source = String::from("class Words {\n");
    for i in 0..30 {
        source.push_str(&format!("    int word{i:02} = 0;\n"));
    }
    let typing_offset = source.chars().count();
    source.push_str("\n}\n");
    let mut app = E2e::launch(&[("Words.java", &source)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(typing_offset, "    word");

    let caret = app.caret_rect();
    let popup = app.completion_popup_rect().expect("the popup must be open");
    // The caret's rect is padded half a point past its row, so the row's
    // middle is the line being typed on.
    assert!(
        popup.bottom() < caret.center().y,
        "the popup ({popup:?}) must sit above the caret's line ({caret:?})"
    );
    assert!(
        popup.height() < 30.0 * 14.0,
        "30 matches must not all be laid out at once: {popup:?}"
    );
}

/// The room for the popup is the pane's, not the text's: a file of a few lines
/// has all of the empty space below it.
#[test]
fn the_popup_of_a_short_file_opens_below_the_caret() {
    let source = "class Words {\n    int word1, word2, word3, word4;\n\n}\n";
    let mut app = E2e::launch(&[("Words.java", source)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(source.find("\n}").unwrap(), "    word");

    let caret = app.caret_rect();
    let popup = app.completion_popup_rect().expect("the popup must be open");
    assert!(popup.top() > caret.center().y, "the popup ({popup:?}) must sit below the caret's line ({caret:?})");
}

/// And a long file's text goes on below the pane, where nothing shows.
#[test]
fn the_popup_on_the_last_visible_row_of_a_long_file_opens_above_the_caret() {
    let mut source = String::from("class Words {\n    int word1, word2, word3, word4;\n");
    source.push_str(&"\n".repeat(100));
    let typing_offset = source.len();
    source.push_str(&"\n".repeat(100));
    source.push_str("}\n");
    let mut app = E2e::launch(&[("Words.java", &source)]);
    app.click_tree("Words.java");
    app.type_into_active_tab(typing_offset, "");
    // Down until the text scrolls along: the caret is then on the last row.
    for _ in 0..40 {
        app.press(egui::Modifiers::NONE, egui::Key::ArrowDown);
    }
    app.type_text("word");

    let caret = app.caret_rect();
    let popup = app.completion_popup_rect().expect("the popup must be open");
    assert!(caret.bottom() > 700.0, "the caret ({caret:?}) must be near the bottom of the 800-point window");
    assert!(popup.bottom() < caret.center().y, "the popup ({popup:?}) must sit above the caret's line ({caret:?})");
}

#[test]
fn an_import_path_lists_the_folder_it_points_to_and_a_folder_opens_onto_its_files() {
    let source = "import { Task } from ''\n";
    let mut app = E2e::launch(&[("app.ts", source), ("main.ts", ""), ("models/task.ts", "")]);
    app.click_tree("app.ts");

    app.type_into_active_tab("import { Task } from '".len(), ".");
    assert!(app.completion_popup_rect().is_none(), "no path before the `/`");
    app.type_text("/");
    assert!(app.completion_popup_rect().is_some(), "a `/` lists the folder");
    assert!(app.shows_containing("models/"));

    app.type_text("mo");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(app.active_tab_text(), "import { Task } from './models/'\n");
    assert!(app.completion_popup_rect().is_some(), "accepting a folder lists what is inside it");

    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(app.active_tab_text(), "import { Task } from './models/task'\n");
}

#[test]
fn an_import_path_goes_through_a_name_the_project_gives_a_folder_in_a_svelte_script_too() {
    let source = "<script lang=\"ts\">\n  import Card from ''\n</script>\n";
    let config = r#"{"compilerOptions": {"paths": {"$lib": ["./src/lib"], "$lib/*": ["./src/lib/*"]}}}"#;
    let mut app = E2e::launch(&[("Page.svelte", source), ("tsconfig.json", config), ("src/lib/Card.svelte", "")]);
    app.click_tree("Page.svelte");

    app.type_into_active_tab(source.find("''").unwrap() + 1, "$l");
    assert!(app.completion_popup_rect().is_some(), "the names of folders are listed");
    app.press(egui::Modifiers::NONE, egui::Key::ArrowDown);
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("from '$lib/'"), "{}", app.active_tab_text());

    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("from '$lib/Card.svelte'"), "{}", app.active_tab_text());
}

#[test]
fn a_node_module_is_imported_by_its_node_name() {
    let source = "import { join } from ''\n";
    let mut app = E2e::launch(&[("app.js", source)]);
    app.click_tree("app.js");

    app.type_into_active_tab("import { join } from '".len(), "node:pa");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert_eq!(app.active_tab_text(), "import { join } from 'node:path'\n");
}

/// The tag and attribute lists come from a language server, so they are
/// covered by the widget's real-server tests (`markup_test.rs`).
#[test]
fn typing_an_html_start_tag_writes_its_end_tag_and_typing_that_goes_past_it() {
    let mut app = E2e::launch(&[("index.html", "<ul></ul>\n")]);
    app.click_tree("index.html");

    app.type_into_active_tab("<ul>".len(), "<li>one</");

    assert_eq!(app.active_tab_text(), "<ul><li>one</li></ul>\n");
}

#[test]
fn typing_a_component_and_a_svelte_block_closes_their_tags() {
    let files = [("Card.tsx", "const Card = () => ();\n"), ("Page.svelte", "<main></main>\n")];
    let mut app = E2e::launch(&files);

    app.click_tree("Card.tsx");
    app.type_into_active_tab("const Card = () => (".len(), "<ul><Item>one</");
    assert_eq!(app.active_tab_text(), "const Card = () => (<ul><Item>one</Item></ul>);\n");

    app.click_tree("Page.svelte");
    app.type_into_active_tab("<main>".len(), "{#if a}<Item>one</{/");
    assert_eq!(app.active_tab_text(), "<main>{#if a}<Item>one</Item>{/if}</main>\n");
}

/// `this` in a companion object is the companion, not the class around it.
#[test]
fn this_in_a_kotlin_companion_object_offers_the_companions_members() {
    let before = "class Shop {\n    val outerStock = 1\n    companion object {\n        val sharedStock = 2\n        fun create() {\n";
    let source = format!("{before}        }}\n    }}\n}}\n");
    let mut app = E2e::launch(&[("Shop.kt", &source)]);
    app.click_tree("Shop.kt");

    app.type_into_active_tab(before.chars().count(), "this.");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("this.create()"), "{}", app.active_tab_text());
}

/// The type is declared in another file, and its name alone is before the `.`.
#[test]
fn a_type_name_and_a_dot_offer_its_static_members() {
    let color = "enum Color {\n    GREEN;\n    int own;\n}\n";
    let before = "class Shop {\n    void run() {\n";
    let shop = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Color.java", color), ("Shop.java", &shop)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "Color.");
    assert!(!app.shows_containing("own"), "only a value has it");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("Color.GREEN"), "{}", app.active_tab_text());
}

#[test]
fn this_in_a_kotlin_extension_offers_the_extended_types_members() {
    let before = "class Shop {\n    val stock = 1\n}\nclass Other {\n    val another = 1\n    fun Shop.tally() {\n";
    let source = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Shop.kt", &source)]);
    app.click_tree("Shop.kt");

    app.type_into_active_tab(before.chars().count(), "this.");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("this.stock"), "{}", app.active_tab_text());
}

/// Typing `this` opens a popup of one row; the members after the `.` need more.
#[test]
fn a_popup_that_follows_a_shorter_one_shows_all_its_rows() {
    let before = "class Shop {\n    int a, b, c, d, e, f;\n    void run() {\n";
    let source = format!("{before}{}    }}\n}}\n", "\n".repeat(12));
    let mut app = E2e::launch(&[("Shop.java", &source)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "this.");

    let popup = app.completion_popup_rect().expect("the popup must be open");
    assert!(popup.height() > 7.0 * 18.0, "7 members in {popup:?}");
}

/// Both the nested type and its own members are read from the outer type's file.
#[test]
fn a_type_declared_in_another_files_type_is_offered_and_completed() {
    let order = "class Order {\n    static class Builder {\n        static Builder start() { return null; }\n    }\n}\n";
    let before = "class Shop {\n    void run() {\n";
    let shop = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Order.java", order), ("Shop.java", &shop)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "Order.");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("Order.Builder"), "{}", app.active_tab_text());

    let after_builder = before.chars().count() + "Order.Builder".len();
    app.type_into_active_tab(after_builder, ".");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("Order.Builder.start()"), "{}", app.active_tab_text());
}

#[test]
fn this_in_a_java_record_offers_the_records_members() {
    let before = "record Point(int across) {\n    int twice() {\n";
    let source = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Point.java", &source)]);
    app.click_tree("Point.java");

    app.type_into_active_tab(before.chars().count(), "this.a");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("this.across"), "{}", app.active_tab_text());
}

#[test]
fn typing_goes_on_after_escape_dismisses_the_popup() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");
    app.type_into_active_tab(body_offset(), "    invent");
    assert!(app.shows_containing("inventoryCount"));

    app.press(egui::Modifiers::NONE, egui::Key::Escape);
    assert!(!app.shows_containing("inventoryCount"), "the popup must be gone");
    app.type_text("ed");

    assert!(app.active_tab_text().contains("    invented"), "{}", app.active_tab_text());
}

#[test]
fn this_offers_the_members_of_a_superclass_in_another_file() {
    let base = "class Base {\n    protected int shelf;\n}\n";
    let before = "class Shop extends Base {\n    void run() {\n";
    let shop = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Base.java", base), ("Shop.java", &shop)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "this.s");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("this.shelf"), "{}", app.active_tab_text());
}

/// From one file to the next, with the calls accepted from the popup too.
#[test]
fn a_dot_after_a_call_offers_what_its_type_has() {
    let clerk = "class Clerk {\n    int badge;\n}\n";
    let store = "class Store {\n    Clerk hire() { return null; }\n}\n";
    let before = "class Shop {\n    Store store;\n    void run() {\n";
    let shop = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Clerk.java", clerk), ("Store.java", store), ("Shop.java", &shop)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "this.store.");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("this.store.hire()"), "{}", app.active_tab_text());

    let after_call = before.chars().count() + "this.store.hire()".len();
    app.type_into_active_tab(after_call, ".");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("this.store.hire().badge"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_on_a_line_of_its_own_and_a_safe_call_offer_members() {
    let before = "class Shop(val next: Shop?) {\n    val stock = 1\n    fun run() {\n";
    let source = format!("{before}    }}\n}}\n");
    let mut app = E2e::launch(&[("Shop.kt", &source)]);
    app.click_tree("Shop.kt");

    app.type_into_active_tab(before.chars().count(), "next?.s");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("next?.stock"), "{}", app.active_tab_text());

    let before = format!("{before}next\n    ");
    let mut app = E2e::launch(&[("Shop.kt", &format!("{before}\n    }}\n}}\n"))]);
    app.click_tree("Shop.kt");
    app.type_into_active_tab(before.chars().count(), ".s");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("next\n    .stock"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_after_a_var_offers_what_its_value_has() {
    let store = "class Store {\n    Store next() { return null; }\n    int stock;\n}\n";
    let before = "class Shop {\n    Store store;\n    void run() {\n        var other = store.next();\n        ";
    let shop = format!("{before}\n    }}\n}}\n");
    let mut app = E2e::launch(&[("Store.java", store), ("Shop.java", &shop)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "other.s");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("other.stock"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_after_it_offers_what_the_list_holds() {
    let order = "class Order(val total: Int)\n";
    let before = "class Shop(val orders: List<Order>) {\n    fun run() {\n        ";
    let shop = format!("{before}\n    }}\n}}\n");
    let mut app = E2e::launch(&[("Order.kt", order), ("Shop.kt", &shop)]);
    app.click_tree("Shop.kt");

    app.type_into_active_tab(before.chars().count(), "orders.forEach { it.t");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("it.total"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_after_a_lambda_offers_what_it_returns() {
    let order = "class Order(val customer: Customer)\n";
    let customer = "class Customer(val name: String)\n";
    let before = "class Shop(val orders: List<Order>) {\n    fun run() {\n        ";
    let shop = format!("{before}\n    }}\n}}\n");
    let mut app = E2e::launch(&[("Order.kt", order), ("Customer.kt", customer), ("Shop.kt", &shop)]);
    app.click_tree("Shop.kt");

    app.type_into_active_tab(before.chars().count(), "orders.map { it.customer }.first().n");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains(".first().name"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_after_a_java_value_offers_the_getters_lombok_adds() {
    let order = "import lombok.Data;\n\n@Data\nclass Order {\n    private String customer;\n}\n";
    let before = "class Shop {\n    void run(Order order) {\n        ";
    let shop = format!("{before}\n    }}\n}}\n");
    let mut app = E2e::launch(&[("Order.java", order), ("Shop.java", &shop)]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "order.getc");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("order.getCustomer"), "{}", app.active_tab_text());
}

/// Knows `java.lang.String`.
struct Strings;

impl fg_extension::TypeLibrary for Strings {
    fn has_type(&self, type_name: &str) -> bool {
        type_name == "java.lang.String"
    }

    fn members(&self, _language_id: &str, type_name: &str, _view: fg_extension::MemberView) -> Option<Vec<fg_extension::TypeMember>> {
        let member = |name: &str, is_common| fg_extension::TypeMember {
            name: name.to_string(),
            kind: fg_extension::MemberKind::Method,
            type_text: "String".to_string(),
            params: Vec::new(),
            read_only: false,
            is_common,
            lambda: None,
        };
        self.has_type(type_name).then(|| vec![member("wait", true), member("concat", false)])
    }

    fn member_type(
        &self,
        _language_id: &str,
        type_name: &str,
        _step: &fg_extension::MemberStep,
    ) -> Option<(String, fg_extension::MemberView)> {
        self.has_type(type_name).then(|| (type_name.to_string(), fg_extension::MemberView::Outside))
    }
}

#[test]
fn a_dot_after_a_string_offers_what_the_jdk_gives_it() {
    let before = "class Shop {\n    private String name;\n    void run() {\n        ";
    let mut app = E2e::launch(&[("Shop.java", &format!("{before}\n    }}\n}}\n"))]);
    app.set_type_library(std::sync::Arc::new(Strings));
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "name.concat(name).");

    // What every object has comes after the string's own.
    assert!(app.shows_containing("concat") && app.shows_containing("wait"));
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("name.concat(name).concat"), "{}", app.active_tab_text());
}

/// A file's first edit has the JDK's types opened, which takes longer than the
/// next letters.
#[test]
fn a_dot_typed_before_the_library_was_open_offers_the_members_once_it_is() {
    let before = "class Shop {\n    private String name;\n    void run() {\n        ";
    let mut app = E2e::launch(&[("Shop.java", &format!("{before}\n        conduct();\n    }}\n}}\n"))]);
    let opening = app.set_loading_type_library();
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "name.con");
    assert!(app.shows_containing("conduct") && !app.shows_containing("concat"), "a word of the file");

    opening.send(crate::type_library::Opened::Library(std::sync::Arc::new(Strings))).unwrap();
    drop(opening);
    app.settle();
    assert!(app.shows_containing("concat"));
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("name.concat"), "{}", app.active_tab_text());
}

#[test]
fn letters_that_a_slow_frame_takes_in_with_the_dot_narrow_its_members_down() {
    let before = "class Shop {\n    private String name;\n    void run() {\n        ";
    let mut app = E2e::launch(&[("Shop.java", &format!("{before}\n    }}\n}}\n"))]);
    app.set_type_library(std::sync::Arc::new(Strings));
    app.click_tree("Shop.java");
    app.type_into_active_tab(before.chars().count(), "name");

    app.type_in_one_frame(".con");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("name.concat"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_after_a_variable_set_to_a_string_offers_its_members() {
    let before = "class Shop {\n    void run() {\n        ";
    let mut app = E2e::launch(&[("Shop.java", &format!("{before}\n    }}\n}}\n"))]);
    app.set_type_library(std::sync::Arc::new(Strings));
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "var name = 1 + \"a\"; name.");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("name.concat"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_in_a_kotlin_file_offers_a_java_types_getters_as_properties() {
    let before = "class Shop {\n    fun run(order: Order) {\n        ";
    let order = "public class Order {\n    private Customer customer;\n    public Customer getCustomer() { return customer; }\n}\n";
    let mut app = E2e::launch(&[
        ("Customer.kt", "class Customer(val last: Order)\n"),
        ("Order.java", order),
        ("Shop.kt", &format!("{before}\n    }}\n}}\n")),
    ]);
    app.click_tree("Shop.kt");

    app.type_into_active_tab(before.chars().count(), "order.cust");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("order.customer\n"), "{}", app.active_tab_text());

    app.type_into_active_tab(before.chars().count() + "order.customer".len(), ".la");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("order.customer.last\n"), "{}", app.active_tab_text());
}

#[test]
fn a_dot_in_a_java_file_offers_a_kotlin_types_properties_as_getters() {
    let before = "class Shop {\n    void run(Customer customer) {\n        ";
    let mut app = E2e::launch(&[
        ("Customer.kt", "class Customer(val last: Order)\n"),
        ("Shop.java", &format!("{before}\n    }}\n}}\n")),
    ]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "customer.getl");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("customer.getLast()"), "{}", app.active_tab_text());
}

#[test]
fn accepting_a_kotlin_extension_function_imports_it() {
    let before = "package shop\n\nclass Shop {\n    fun run(order: Order) {\n        ";
    let mut app = E2e::launch(&[
        ("Mappers.kt", "package shop.api\n\nimport shop.Order\n\nfun Order.toDto(): Dto = Dto()\n"),
        ("Order.kt", "package shop\n\nclass Order(val id: Long)\n"),
        ("Shop.kt", &format!("{before}\n    }}\n}}\n")),
    ]);
    app.click_tree("Shop.kt");
    app.read_free_members(fg_core::Language::Kotlin);

    app.type_into_active_tab(before.chars().count(), "order.to");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    app.type_text(".x");

    let text = app.active_tab_text();
    assert!(text.starts_with("package shop\n\nimport shop.api.toDto\n\nclass Shop"), "{text}");
    assert!(text.contains("        order.toDto().x\n"), "{text}");
}

#[test]
fn accepting_a_type_of_another_file_imports_it_without_a_server() {
    let before = "package shop;\n\nclass Shop {\n    // Order\n    void run() {\n        ";
    let mut app = E2e::launch(&[
        ("Order.java", "package shop.data;\n\npublic class Order {\n}\n"),
        ("Shop.java", &format!("{before}\n    }}\n}}\n")),
    ]);
    app.click_tree("Shop.java");
    app.read_free_members(fg_core::Language::Java);

    app.type_into_active_tab(before.chars().count(), "Orde");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    app.type_text(" x;");

    let text = app.active_tab_text();
    assert!(text.starts_with("package shop;\n\nimport shop.data.Order;\n\nclass Shop"), "{text}");
    assert!(text.contains("        Order x;\n"), "{text}");
}

#[test]
fn a_variable_is_named_after_its_type_and_enter_goes_on_to_the_next_line() {
    let before = "class Shop {\n    void run() {\n        ";
    let mut app = E2e::launch(&[("Shop.java", &format!("{before}\n    }}\n}}\n"))]);
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "OrderService ser");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    app.type_text(", Order order");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    app.type_text("x");

    let text = app.active_tab_text();
    assert!(text.contains("        OrderService service, Order order\n        x\n"), "{text}");
}

#[test]
fn a_name_is_completed_by_the_capitals_of_its_words() {
    let mut app = E2e::launch(&[("Words.java", WORDS_JAVA)]);
    app.click_tree("Words.java");

    app.type_into_active_tab(body_offset(), "    invC");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("\n    inventoryCount}"), "{}", app.active_tab_text());
}

#[test]
fn alt_enter_on_a_name_without_its_import_offers_it_without_a_server() {
    let before = "package shop;\n\nclass Shop {\n    Order";
    let mut app = E2e::launch(&[
        ("Order.java", "package shop.data;\n\npublic class Order {\n}\n"),
        ("Order2.java", "package shop.api;\n\npublic class Order {\n}\n"),
        ("Shop.java", &format!("{before} order;\n}}\n")),
    ]);
    app.click_tree("Shop.java");
    app.read_free_members(fg_core::Language::Java);

    app.type_into_active_tab(before.chars().count(), "");
    app.press(egui::Modifiers::ALT, egui::Key::Enter);
    assert!(["shop.api.Order", "shop.data.Order"].iter().all(|name| app.shows_containing(name)), "{}", app.active_tab_text());
    app.press(egui::Modifiers::NONE, egui::Key::ArrowDown);
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    // The caret is still after the name.
    app.type_text("s");

    let text = app.active_tab_text();
    assert_eq!(text, "package shop;\n\nimport shop.data.Order;\n\nclass Shop {\n    Orders order;\n}\n");
    app.press(egui::Modifiers::ALT, egui::Key::Enter);
    assert_eq!(app.active_tab_text(), text, "nothing is called that");
}

/// The other tab was edited, and is not saved.
#[test]
fn a_dot_lists_what_another_tab_declares_by_now() {
    let before = "class Shop {\n    void run(Order order) {\n        ";
    let mut app = E2e::launch(&[("Order.java", "class Order {\n    \n}\n"), ("Shop.java", &format!("{before}\n    }}\n}}\n"))]);
    app.click_tree("Order.java");
    app.type_into_active_tab("class Order {\n    ".chars().count(), "int quantity;");
    app.click_tree("Shop.java");

    app.type_into_active_tab(before.chars().count(), "order.qu");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    assert!(app.active_tab_text().contains("order.quantity"), "{}", app.active_tab_text());
}

#[test]
fn alt_enter_on_a_name_with_nothing_to_import_says_so() {
    let before = "package shop;\n\nclass Shop {\n    Order";
    let mut app = E2e::launch(&[("Shop.java", &format!("{before} order;\n}}\n"))]);
    app.click_tree("Shop.java");
    app.read_free_members(fg_core::Language::Java);

    app.type_into_active_tab(before.chars().count(), "");
    app.press(egui::Modifiers::ALT, egui::Key::Enter);

    assert!(app.shows_containing(&fg_i18n::msg::no_import_found("Order")), "nothing is called that");
}

#[test]
fn alt_enter_on_a_function_that_extends_a_type_imports_it() {
    let before = "package shop\n\nclass Shop {\n    fun run(order: Order) = order.toDt";
    let mut app = E2e::launch(&[
        ("Order.kt", "package shop\n\nclass Order\n"),
        ("Orders.kt", "package shop.data\n\nimport shop.Order\n\nfun Order.toDto(): String = \"\"\nfun Int.toDto(): String = \"\"\n"),
        ("Shop.kt", &format!("{before}o()\n}}\n")),
    ]);
    app.click_tree("Shop.kt");
    app.read_free_members(fg_core::Language::Kotlin);

    app.type_into_active_tab(before.chars().count(), "");
    app.press(egui::Modifiers::ALT, egui::Key::Enter);
    assert!(app.shows_containing("shop.data.toDto"));
    app.press(egui::Modifiers::NONE, egui::Key::Enter);

    let text = app.active_tab_text();
    assert_eq!(text, "package shop\n\nimport shop.data.toDto\n\nclass Shop {\n    fun run(order: Order) = order.toDto()\n}\n");
    app.press(egui::Modifiers::ALT, egui::Key::Enter);
    assert!(!app.shows_containing("Import shop.data.toDto"));
}

#[test]
fn one_import_after_another_is_offered() {
    let before = "package shop;\n\nclass Shop {\n    ";
    let mut app = E2e::launch(&[
        ("Order.java", "package shop.data;\n\npublic class Order {\n}\n"),
        ("Buyer.java", "package shop.data;\n\npublic class Buyer {\n}\n"),
        ("Shop.java", &format!("{before}Buyer buyer;\n    Order order;\n}}\n")),
    ]);
    app.click_tree("Shop.java");
    app.read_free_members(fg_core::Language::Java);

    app.type_into_active_tab(before.chars().count(), "");
    for _ in 0..2 {
        app.press(egui::Modifiers::ALT, egui::Key::Enter);
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        app.press(egui::Modifiers::NONE, egui::Key::ArrowDown);
    }

    let text = app.active_tab_text();
    assert!(text.starts_with("package shop;\n\nimport shop.data.Buyer;\nimport shop.data.Order;\n\nclass"), "{text}");
    assert!(text.ends_with("{\n    Buyer buyer;\n    Order order;\n}\n"), "{text}");
}

/// A class with `imports` above it and `line` in its `main`, where the caret
/// goes after `line`, in a folder with no build. The library is this machine's
/// JDK; `None` without one.
fn standalone(imports: &str, line: &str) -> Option<(E2e, usize)> {
    let source = format!("{imports}public class TwoSum {{\n    public static void main(String[] args) {{\n        {line}\n    }}\n}}\n");
    let mut app = E2e::launch(&[("TwoSum.java", &source), ("Shelf.java", "package shop;\npublic class Shelf {\n    public static int size() { return 1; }\n}\n")]);
    let library = test_support::languages().handles().iter().find_map(|extension| extension.type_library(&app.path(""), &[]))?;
    app.set_type_library(library);
    app.click_tree("TwoSum.java");
    Some((app, source.find(line).unwrap() + line.len()))
}

/// `Arrays`, and any other type: of the JDK's packages or of the project's.
#[test]
fn a_dot_after_a_type_without_its_import_lists_its_members_and_imports_it() {
    for (typed, member, import) in [
        ("Arrays.asL", "asList", "java.util.Arrays"),
        ("Collectors.toL", "toList", "java.util.stream.Collectors"),
        ("LocalDate.no", "now", "java.time.LocalDate"),
        ("Files.readS", "readString", "java.nio.file.Files"),
        ("List.o", "of", "java.util.List"),
        ("Map.entr", "entry", "java.util.Map"),
        ("Optional.emp", "empty", "java.util.Optional"),
        ("Shelf.si", "size", "shop.Shelf"),
    ] {
        let Some((mut app, caret)) = standalone("", "var found =") else { return };
        app.type_into_active_tab(caret, &format!(" {typed}"));
        assert!(app.shows_containing(member), "{typed} lists {member}");
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        let text = app.active_tab_text();
        let (receiver, _) = typed.split_once('.').unwrap();
        assert!(text.contains(&format!("var found = {receiver}.{member}(")), "{text}");
        assert_eq!(text.matches("import ").count(), 1, "{text}");
        assert!(text.starts_with(&format!("import {import};")), "{text}");
    }
}

/// Neither one imported by its package nor one of `java.lang` is imported.
#[test]
fn a_dot_after_a_type_the_file_has_imports_nothing() {
    for (imports, typed, written) in [("import java.util.*;\n\n", "List.o", "List.of("), ("", "Integer.parseI", "Integer.parseInt(")] {
        let Some((mut app, caret)) = standalone(imports, "var found =") else { return };
        app.type_into_active_tab(caret, &format!(" {typed}"));
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        let text = app.active_tab_text();
        assert!(text.contains(written) && text.starts_with(&format!("{imports}public class")), "{text}");
    }
}

#[test]
fn the_name_of_a_type_without_its_import_is_offered_with_it() {
    let Some((mut app, caret)) = standalone("", "var found =") else { return };
    app.type_into_active_tab(caret, " Arrays");
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    let text = app.active_tab_text();
    assert!(text.starts_with("import java.util.Arrays;") && text.contains("var found = Arrays\n"), "{text}");
}

#[test]
fn ctrl_space_behind_a_dot_lists_the_members_there() {
    for imports in ["", "import java.util.Arrays;\n\n"] {
        let Some((mut app, caret)) = standalone(imports, "Arrays.asL") else { return };
        app.type_into_active_tab(caret, "");
        app.press(egui::Modifiers::COMMAND, egui::Key::Space);
        assert!(app.shows_containing("asList"));
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        let text = app.active_tab_text();
        assert!(text.contains("        Arrays.asList(") && text.matches("import java.util.Arrays;").count() == 1, "{text}");
    }
}

/// Types `typed` below the `package` of a file whose project has `shop.data`.
fn in_an_import(file: &str, typed: &str) -> Option<E2e> {
    let source = format!("package app{end}\n\n\n\nclass Main {{\n}}\n", end = if file.ends_with(".kt") { "" } else { ";" });
    let mut app = E2e::launch(&[
        (file, &source),
        ("Order.java", "package shop.data;\n\npublic class Order {\n    public static int count() { return 1; }\n    public static class Line {\n    }\n}\n"),
        ("Hidden.java", "package shop.data;\n\nclass Hidden {\n}\n"),
    ]);
    let library = test_support::languages().handles().iter().find_map(|extension| extension.type_library(&app.path(""), &[]))?;
    app.set_type_library(library);
    app.click_tree(file);
    let language = if file.ends_with(".kt") { fg_core::Language::Kotlin } else { fg_core::Language::Java };
    app.read_free_members(language);
    app.type_into_active_tab(source.find("\n\n\n").unwrap() + 2, typed);
    Some(app)
}

#[test]
fn the_path_of_an_import_is_completed_one_name_after_another() {
    for (file, ending) in [("Main.java", ";"), ("Main.kt", "")] {
        let Some(mut app) = in_an_import(file, "import java.") else { return };
        assert!(app.shows_containing("util") && app.shows_containing("time"), "{file} lists the packages");
        app.type_text("ut");
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        assert!(app.active_tab_text().contains("\nimport java.util.\n"), "{}", app.active_tab_text());
        assert!(app.shows_containing("jar") && app.shows_containing("zip"), "{file} goes on with what is in it");
        app.type_text("Arr");
        assert!(app.shows_containing("ArrayList"));
        app.type_text("ayLis");
        app.press(egui::Modifiers::NONE, egui::Key::Enter);
        let text = app.active_tab_text();
        assert!(text.contains(&format!("\nimport java.util.ArrayList{ending}\n")), "{text}");
        assert!(!app.shows_containing("ArrayList"), "{file} is done");
    }
}

#[test]
fn an_import_lists_the_projects_packages_and_the_types_others_may_use() {
    let Some(mut app) = in_an_import("Main.java", "import sho") else { return };
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("\nimport shop.data.\n"), "{}", app.active_tab_text());
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("\nimport shop.data.Order;\n"), "{}", app.active_tab_text());

    let Some(mut app) = in_an_import("Main.java", "import shop.data.Hid") else { return };
    app.press(egui::Modifiers::NONE, egui::Key::Tab);
    assert!(!app.active_tab_text().contains("Hidden"), "seen in its own package alone");
}

#[test]
fn a_static_import_goes_on_with_what_a_type_has() {
    for (typed, written) in [("shop.data.Ord\tcou\t", "shop.data.Order.count;"), ("java.util.Collec\t", "java.util.Collection."), ("java.util.Collections.emptyLi\t", "java.util.Collections.emptyList;")] {
        let Some(mut app) = in_an_import("Main.java", "import static ") else { return };
        for part in typed.split_inclusive('\t') {
            app.type_text(part.trim_end_matches('\t'));
            app.press(egui::Modifiers::NONE, egui::Key::Tab);
        }
        let text = app.active_tab_text();
        assert!(text.contains(&format!("\nimport static {written}\n")), "{text}");
    }
}

#[test]
fn the_word_static_is_still_offered_after_import() {
    let Some(mut app) = in_an_import("Main.java", "import stat") else { return };
    app.press(egui::Modifiers::NONE, egui::Key::Enter);
    assert!(app.active_tab_text().contains("\nimport static\n"), "{}", app.active_tab_text());
}
