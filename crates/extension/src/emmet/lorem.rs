//! `lorem`: text to fill a page with.

const WORDS: &str = "lorem ipsum dolor sit amet consectetur adipisicing elit sed do eiusmod tempor incididunt ut labore \
et dolore magna aliqua enim ad minim veniam quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo \
consequat duis aute irure in reprehenderit voluptate velit esse cillum eu fugiat nulla pariatur excepteur sint \
occaecat cupidatat non proident sunt in culpa qui officia deserunt mollit anim id est laborum";

/// How many words `name` asks for: 30 for `lorem`, 5 for `lorem5`.
pub(super) fn words_asked(name: &str) -> Option<usize> {
    let count = name.strip_prefix("lorem")?;
    if count.is_empty() { Some(30) } else { count.parse().ok().filter(|count| (1..=500).contains(count)) }
}

/// A sentence of `count` words. Each `index` begins elsewhere, the first with
/// the words everybody knows.
pub(super) fn sentence(count: usize, index: usize) -> String {
    let words: Vec<&str> = WORDS.split_whitespace().collect();
    let from = (index.max(1) - 1) * 13;
    let mut text = String::new();
    for at in 0..count {
        let word = words[(from + at) % words.len()];
        match at {
            0 => text.extend(word[..1].to_uppercase().chars().chain(word[1..].chars())),
            _ => {
                text.push_str(if at % 9 == 5 { ", " } else { " " });
                text.push_str(word);
            }
        }
    }
    text.push('.');
    text
}
