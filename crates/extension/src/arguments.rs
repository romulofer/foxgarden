//! Splitting a run configuration's argument line the way a shell would, so
//! `-Dgreeting="hello world"` stays one argument.

/// Splits `line` into arguments: whitespace separates them, single quotes
/// keep everything literal, double quotes keep whitespace and single quotes,
/// and a backslash escapes a following quote, backslash or whitespace.
/// Before any other character a backslash is literal, so a Windows path like
/// `C:\work\app` needs no escaping. Quotes are removed; an empty pair (`""`)
/// is an empty argument. An unclosed quote runs to the end of the line.
pub fn split_arguments(line: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    // Whether `current` is an argument even if empty (`""` was seen).
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => current.push(c),
            (_, '\\') => match chars.peek() {
                Some(&next) if next == '"' || next == '\\' || (quote.is_none() && (next == '\'' || next.is_whitespace())) => {
                    current.push(next);
                    chars.next();
                    started = true;
                }
                _ => {
                    current.push('\\');
                    started = true;
                }
            },
            (Some('"'), '"') => quote = None,
            (Some(_), _) => current.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, _) if c.is_whitespace() => {
                if started {
                    arguments.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, _) => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        arguments.push(current);
    }
    arguments
}

#[cfg(test)]
#[path = "arguments_test.rs"]
mod arguments_test;
