use super::*;

fn parsed(language: tree_sitter_language::LanguageFn, source: &str) -> tree_sitter::Tree {
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&language.into()).unwrap();
    parser.parse(source, None).unwrap()
}

#[test]
fn its_queries_fit_its_grammars() {
    let contributions = MarkdownExtension.contributions();
    let blocks: tree_sitter::Language = tree_sitter_md::LANGUAGE.into();
    let inline: tree_sitter::Language = tree_sitter_md::INLINE_LANGUAGE.into();
    for (language, query) in [
        (&blocks, contributions.grammars[0].highlight_query.as_deref().unwrap()),
        (&inline, contributions.grammars[1].highlight_query.as_deref().unwrap()),
        (&blocks, INJECTIONS),
    ] {
        tree_sitter::Query::new(language, query).unwrap();
    }
}

#[test]
fn prose_completes_nothing_but_what_the_server_knows() {
    let word = |marked: &str| {
        let byte = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        let tree = parsed(tree_sitter_md::LANGUAGE, &source);
        let site = MarkdownExtension.completion_site(MARKDOWN, &tree, &source, byte).unwrap();
        assert!(site.server_only);
        source[site.word_start..byte].to_string()
    };
    assert_eq!(word("see [[Read|"), "Read");
    assert_eq!(word("see [x](docs/a|)"), "docs/a");
    assert_eq!(word("see [x](a.md#hea|)"), "hea");
    assert_eq!(word("some wo|"), "wo");
    assert_eq!(word("caf\u{e9}\u{3000}wo|"), "wo");
}

#[test]
fn the_server_is_pinned() {
    let install = server().install.expect("a release for this platform");
    let InstallMethod::Archive { download_url, sha256, kind, .. } = install.method else { panic!("a download") };
    assert!(download_url.starts_with("https://github.com/artempyanykh/marksman/releases/download/"), "{download_url}");
    assert_eq!((sha256.len(), kind), (64, ArchiveKind::Program));
}
