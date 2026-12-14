use super::*;
use test_support::{install_grammars, tempdir, write_file};

fn labels(items: &[CompletionItem]) -> Vec<&str> {
    items.iter().map(|item| item.label.as_str()).collect()
}

fn script_site(content: std::ops::Range<usize>) -> ModulePathSite {
    ModulePathSite {
        content,
        implied_extensions: vec![".d.ts".into(), ".ts".into(), ".tsx".into()],
        bare_names_are_packages: true,
    }
}

#[test]
fn a_folder_lists_folders_with_a_slash_and_files_without_their_implied_extension() {
    let dir = tempdir();
    let current = write_file(dir.path(), "src/app.ts", "");
    write_file(dir.path(), "src/task.ts", "");
    write_file(dir.path(), "src/types.d.ts", "");
    write_file(dir.path(), "src/logo.svg", "");
    write_file(dir.path(), "src/.env", "");
    write_file(dir.path(), "src/models/task.ts", "");

    let items = folder_entries(&dir.path().join("src"), &current, &[".d.ts".into(), ".ts".into()]);
    assert_eq!(labels(&items), ["logo.svg", "models/", "task", "types"]);
    let task = items.iter().find(|item| item.label == "task").unwrap();
    assert_eq!(task.kind, CompletionKind::File);
    assert_eq!(task.detail.as_deref(), Some("task.ts"));
    let models = items.iter().find(|item| item.label == "models/").unwrap();
    assert_eq!(models.kind, CompletionKind::Folder);
    assert_eq!(items.iter().find(|item| item.label == "logo.svg").unwrap().detail, None);
}

#[test]
fn a_file_and_its_compiled_twin_are_offered_once() {
    let dir = tempdir();
    let current = write_file(dir.path(), "main.ts", "");
    write_file(dir.path(), "util.ts", "");
    write_file(dir.path(), "util.tsx", "");
    let items = folder_entries(dir.path(), &current, &[".ts".into(), ".tsx".into()]);
    assert_eq!(labels(&items), ["util"]);
}

#[test]
fn the_typed_folder_is_read_relative_to_the_file_and_the_last_segment_filters() {
    let dir = tempdir();
    let current = write_file(dir.path(), "src/pages/home.ts", "");
    write_file(dir.path(), "src/models/task.ts", "");
    // `import { Task } from '../models/ta'`, content starting at byte 22.
    let (anchor, items) = candidates(&script_site(22..35), "../models/ta", &current).expect("a relative path");
    assert_eq!(anchor, 22 + "../models/".len());
    assert_eq!(labels(&items), ["task"]);
}

#[test]
fn package_names_and_absolute_paths_are_not_completed() {
    let dir = tempdir();
    let current = write_file(dir.path(), "main.ts", "");
    assert!(candidates(&script_site(0..5), "react", &current).is_none());
    assert!(candidates(&script_site(0..5), "/etc/", &current).is_none());
    assert!(candidates(&script_site(0..1), ".", &current).is_none());

    let stylesheet = ModulePathSite {
        content: 0..0,
        implied_extensions: Vec::new(),
        bare_names_are_packages: false,
    };
    write_file(dir.path(), "base.css", "");
    let (anchor, items) = candidates(&stylesheet, "ba", &current).expect("relative without ./");
    assert_eq!(anchor, 0);
    assert_eq!(labels(&items), ["base.css"]);
}

#[test]
fn the_popup_opens_inside_an_import_specifier_only() {
    install_grammars();
    let dir = tempdir();
    let current = write_file(dir.path(), "src/app.ts", "");
    write_file(dir.path(), "src/models/task.ts", "");
    write_file(dir.path(), "src/main.ts", "");
    let language = Language::new("typescript");
    let parse = |text: &str| syntax::IncrementalParser::new(language).unwrap().parse(text).clone();

    let text = "import { Task } from './'\n";
    let cursor = text.find("'\n").unwrap();
    let popup = popup_at(language, &parse(text), text, cursor, &current).expect("a path site").expect("entries");
    assert_eq!(popup.anchor_byte(), cursor);
    assert_eq!(labels(&popup.visible(text, cursor).into_iter().cloned().collect::<Vec<_>>()), ["main", "models/"]);

    let nothing_matches = "import { Task } from './zz'\n";
    let cursor = nothing_matches.find("'\n").unwrap();
    assert!(popup_at(language, &parse(nothing_matches), nothing_matches, cursor, &current).expect("a path site").is_none());

    let plain = "const s = './'\n";
    assert!(popup_at(language, &parse(plain), plain, plain.find("'\n").unwrap(), &current).is_none());
}
