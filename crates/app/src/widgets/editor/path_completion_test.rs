use super::*;
use test_support::{install_grammars, tempdir, write_file};

const TYPESCRIPT: Language = Language::new("typescript");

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
    let (anchor, items) = candidates(&script_site(22..35), TYPESCRIPT, "../models/ta", &current).expect("a relative path");
    assert_eq!(anchor, 22 + "../models/".len());
    assert_eq!(labels(&items), ["task"]);
}

#[test]
fn absolute_paths_and_the_dots_of_a_relative_one_are_not_completed() {
    install_grammars();
    let dir = tempdir();
    let current = write_file(dir.path(), "main.ts", "");
    assert!(candidates(&script_site(0..5), TYPESCRIPT, "/etc/", &current).is_none());
    assert!(candidates(&script_site(0..1), TYPESCRIPT, ".", &current).is_none());
    assert!(candidates(&script_site(0..2), TYPESCRIPT, "..", &current).is_none());

    let stylesheet = ModulePathSite {
        content: 0..0,
        implied_extensions: Vec::new(),
        bare_names_are_packages: false,
    };
    write_file(dir.path(), "base.css", "");
    let (anchor, items) = candidates(&stylesheet, Language::new("css"), "ba", &current).expect("relative without ./");
    assert_eq!(anchor, 0);
    assert_eq!(labels(&items), ["base.css"]);
}

#[test]
fn a_path_relative_to_no_file_lists_packages_and_the_folders_with_a_name() {
    install_grammars();
    let dir = tempdir();
    let current = write_file(dir.path(), "src/pages/home.ts", "");
    write_file(dir.path(), "src/models/task.ts", "");
    write_file(dir.path(), "package.json", r#"{"dependencies": {"react": "^19.0.0"}}"#);
    write_file(dir.path(), "tsconfig.json", r#"{"compilerOptions": {"paths": {"@/*": ["./src/*"]}}}"#);

    let (anchor, items) = candidates(&script_site(5..7), TYPESCRIPT, "re", &current).expect("a name");
    assert_eq!(anchor, 5);
    assert_eq!(labels(&items), ["@/", "react"]);
    assert_eq!(items[0].kind, CompletionKind::Folder);
    assert_eq!(items[1].kind, CompletionKind::File);
    assert_eq!(items[1].detail.as_deref(), Some("^19.0.0"));

    let (anchor, items) = candidates(&script_site(5..16), TYPESCRIPT, "@/models/ta", &current).expect("a named folder");
    assert_eq!(anchor, 5 + "@/models/".len());
    assert_eq!(labels(&items), ["task"]);
}

/// Two extensions answer for one language, and a relative path has a name that
/// is no file.
#[test]
fn the_modules_of_a_framework_are_listed_with_the_packages() {
    install_grammars();
    let dir = tempdir();
    let current = write_file(dir.path(), "src/routes/+page.ts", "");
    write_file(dir.path(), "src/routes/list.ts", "");
    write_file(dir.path(), "package.json", r#"{"dependencies": {"@sveltejs/kit": "3"}}"#);
    write_file(dir.path(), "node_modules/@sveltejs/kit/types/index.d.ts", "declare module '$app/state' {\n");

    let (_, items) = candidates(&script_site(0..0), TYPESCRIPT, "", &current).expect("names");
    assert_eq!(labels(&items), ["@sveltejs/kit", "$app/state"]);
    let (anchor, items) = candidates(&script_site(0..7), TYPESCRIPT, "$app/st", &current).expect("the rest of a name");
    assert_eq!((anchor, labels(&items)), (5, vec!["state"]));
    let (_, items) = candidates(&script_site(0..2), TYPESCRIPT, "./", &current).expect("the folder");
    assert_eq!(labels(&items), ["list", "$types"]);
}

#[test]
fn a_named_folder_lists_the_files_with_its_ending_and_each_name_once() {
    let dir = tempdir();
    let current = write_file(dir.path(), "src/home.ts", "");
    for file in ["en.js", "en.d.ts", "readme.md", "deep/a.js", "node_modules/a.js"] {
        write_file(dir.path(), &format!("locale/{file}"), "");
    }
    let folder = |ending: Option<&str>| fg_extension::ModulePathFolder {
        path: dir.path().join("locale"),
        ending: ending.map(str::to_string),
    };
    let name = fg_extension::ModulePathName { text: "deep/".to_string(), detail: Some("named".to_string()) };
    let targets = |ending| ModulePathTargets { names: vec![name.clone()], folders: vec![folder(ending)] };

    let items = target_items(targets(Some(".js")), &current, &[".d.ts".into()]);
    assert_eq!(labels(&items), ["deep/", "en"]);
    assert_eq!(items[0].detail.as_deref(), Some("named"));
    let items = target_items(targets(None), &current, &[".d.ts".into()]);
    assert_eq!(labels(&items), ["deep/", "en", "en.js", "readme.md"]);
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
