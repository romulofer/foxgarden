use super::*;

fn edited(rope: &Rope, old: &str, new: &str) -> Rope {
    edited_rope(rope, old, new, &syntax::diff_edit(old, new))
}

#[test]
fn an_edit_gives_the_new_text_whatever_it_changes() {
    let texts = ["", "a", "class A {}\n", "class Ação { }\r\n", "class Ação {\r\n}\r\n", "日本語\n", "日語\n", "\n\n\n", "x\r", "x\r\n"];
    for old in texts {
        for new in texts {
            let rope = edited(&Rope::from_str(old), old, new);
            assert_eq!(rope, new, "{old:?} to {new:?}");
            assert_eq!(rope.len_lines(), Rope::from_str(new).len_lines(), "{old:?} to {new:?}");
        }
    }
}

#[test]
fn a_rope_that_holds_another_text_is_not_built_on() {
    assert_eq!(edited(&Rope::from_str("abc"), "abd", "abdx"), "abdx");
}
