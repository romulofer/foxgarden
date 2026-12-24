//! How a name fits what was typed of it: by its start, or by the starts of the
//! words it is made of (`OrDt` for `OrderDto`).

/// The best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameMatch {
    /// The name starts with what was typed.
    Start,
    /// The same, but for upper and lower case.
    StartInAnyCase,
    /// Each capital typed starts the next word of the name: `gOBI` for
    /// `getOrderById`, `MV` for `MAX_VALUE`.
    Words,
    /// The same with words left out: `gBI`.
    SomeWords,
}

/// How `name` fits `typed`, if it does. Only a capital skips letters, so that
/// `or` does not stand for every `openReader`.
pub fn match_name(name: &str, typed: &str) -> Option<NameMatch> {
    if name.starts_with(typed) {
        return Some(NameMatch::Start);
    }
    let mut letters = name.chars();
    if typed.chars().all(|wanted| letters.next().is_some_and(|letter| is_same(letter, wanted))) {
        return Some(NameMatch::StartInAnyCase);
    }
    if !may_skip_letters(typed) || !has_letters_of(name, typed) {
        return None;
    }
    let letters: Vec<char> = name.chars().collect();
    let fits = [NameMatch::Words, NameMatch::SomeWords];
    fits.into_iter().find(|fit| fits_the_words(&letters, typed, *fit == NameMatch::SomeWords))
}

/// Whether `typed` may stand for a name that does not start with it.
pub fn may_skip_letters(typed: &str) -> bool {
    typed.chars().skip(1).any(char::is_uppercase)
}

fn is_same(letter: char, other: char) -> bool {
    letter == other || letter.to_lowercase().eq(other.to_lowercase())
}

/// Whether `name` starts with the first letter of `typed` and has the others
/// further on, in order. Told quickly, and true of few names.
fn has_letters_of(name: &str, typed: &str) -> bool {
    let mut letters = name.chars();
    let mut typed = typed.chars();
    letters.next() == typed.next() && typed.all(|wanted| letters.any(|letter| is_same(letter, wanted)))
}

/// Every way through `letters` is followed at once: the first `S` of
/// `orderServiceStatus` is not the one `oSt` means.
fn fits_the_words(letters: &[char], typed: &str, may_leave_words_out: bool) -> bool {
    // Where the last letter typed may be, in order.
    let mut places = vec![0];
    for wanted in typed.chars().skip(1) {
        let mut next = Vec::new();
        // The place before `at`, unless a word that starts between them would
        // be left out.
        let mut from = None;
        for at in places[0] + 1..letters.len() {
            let follows = places.binary_search(&(at - 1)).is_ok();
            if follows {
                from = Some(at - 1);
            }
            let letter = letters[at];
            let starts_a_word = starts_a_word(letters, at);
            // A capital is one in the name too, or starts a word of `a_name`.
            let is_wanted = letter == wanted
                || (is_same(letter, wanted) && (!wanted.is_uppercase() || letters[at - 1] == '_'));
            if is_wanted && (follows || (wanted.is_uppercase() && starts_a_word && from.is_some())) {
                next.push(at);
            }
            if starts_a_word && !may_leave_words_out {
                from = None;
            }
        }
        if next.is_empty() {
            return false;
        }
        places = next;
    }
    true
}

/// Whether the letter at `at`, not the first, starts a word: `C` in
/// `orderCache`, `LRUCache` and `lru_cache`.
fn starts_a_word(letters: &[char], at: usize) -> bool {
    let follows_a_capital = letters[at - 1].is_uppercase();
    let is_followed_by_a_small_one = letters.get(at + 1).is_some_and(|letter| letter.is_lowercase());
    letters[at - 1] == '_' || (letters[at].is_uppercase() && (!follows_a_capital || is_followed_by_a_small_one))
}

#[cfg(test)]
#[path = "name_match_test.rs"]
mod name_match_test;
