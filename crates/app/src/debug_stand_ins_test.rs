use super::*;

fn kotlin() -> Language {
    Language::new("kotlin")
}

/// A project of `files`, and what the debugger is told of them.
fn stand_ins(files: &[(&str, &str)]) -> (tempfile::TempDir, StandIns) {
    test_support::install_grammars();
    let dir = test_support::tempdir();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let found = StandIns::of(files.iter().map(|(name, _)| (dir.path().join(name), kotlin())).collect()).unwrap();
    (dir, found)
}

const SHOP: &str = "package shop\n\nclass Shop {\n    val a = 1\n}\n";

#[test]
fn breakpoints_go_to_a_file_the_debugger_reads_and_come_back_as_the_real_one() {
    let (dir, found) = stand_ins(&[("src/Shop.kt", SHOP)]);
    let real = dir.path().join("src/Shop.kt");
    let sent = found.to_send(&real);
    assert!(sent.ends_with("shop/Shop.kt") && sent.starts_with(&found.roots()[0]), "{sent:?}");
    assert!(std::fs::read_to_string(&sent).unwrap().contains("class Shop{"));

    let expected = Found { path: real, language: kotlin(), is_inlined: false };
    assert_eq!(found.find("Shop.a()", Some(&sent), 3), Some(expected));
    let java = dir.path().join("Main.java");
    assert_eq!(found.to_send(&java), java, "the debugger reads that itself");
    assert_eq!(found.find("Main.main(String[])", Some(&java), 3), None);
}

#[test]
fn a_file_is_found_by_the_name_of_a_class_too() {
    let (dir, found) = stand_ins(&[("Shop.kt", SHOP), ("other/Shop.kt", &SHOP.replace("package shop", "package other"))]);
    let root = &found.roots()[0];
    let find = |path: &str| found.find("Shop.a()", Some(&root.join(path)), 0).unwrap().path;
    assert_eq!(find("shop/Shop"), dir.path().join("Shop.kt"));
    assert_eq!(find("other/Shop"), dir.path().join("other/Shop.kt"));
}

#[test]
fn files_of_one_name_in_two_modules_are_kept_apart() {
    let (dir, found) = stand_ins(&[("a/Main.kt", "fun main() {}\n"), ("b/Main.kt", "fun main() {}\n")]);
    let [first, second] = ["a/Main.kt", "b/Main.kt"].map(|name| found.to_send(&dir.path().join(name)));
    assert_ne!(first, second);
    assert_eq!(found.find("MainKt.main()", Some(&second), 0).unwrap().path, dir.path().join("b/Main.kt"));
}

/// jdt.ls copies them to its output folder and finds them there; the history has
/// a folder called like each file.
#[test]
fn a_copy_the_debugger_came_upon_stands_for_the_file_it_was_made_from() {
    const MAIN: &str = "package app\n\nfun main() {}\n";
    let (dir, found) = stand_ins(&[("a/src/Main.kt", MAIN), ("b/src/Main.kt", MAIN)]);
    let find = |path: &str| found.find("MainKt.main()", Some(&dir.path().join(path)), 2).map(|found| found.path);
    assert_eq!(find("a/bin/main/app/Main.kt"), Some(dir.path().join("a/src/Main.kt")));
    assert_eq!(find("b/bin/main/app/Main.kt"), Some(dir.path().join("b/src/Main.kt")));
    assert_eq!(find("b/bin/main/app/MainKt.java"), None, "a file of the debugger's own language");
    assert_eq!(find("b/bin/main/other/Main.kt"), None);
}

#[test]
fn a_copy_that_is_in_the_projects_tree_is_none_of_its_sources() {
    const MAIN: &str = "package app\n\nfun main() {}\n";
    let source = "kotlin/shop/src/main/kotlin/app/Main.kt";
    let copy = "kotlin/shop/bin/main/app/Main.kt";
    for files in [[(source, MAIN), (copy, MAIN)], [(copy, MAIN), (source, MAIN)]] {
        let (dir, found) = stand_ins(&files);
        let copy = dir.path().join(copy);
        assert_eq!(found.find("MainKt.main()", Some(&copy), 2).unwrap().path, dir.path().join(source));
        assert_eq!(found.to_send(&copy), copy);
    }
}

#[test]
fn code_in_no_named_class_is_found_by_the_class_around_it_unless_two_files_have_one() {
    let (dir, found) = stand_ins(&[
        ("Shop.kt", SHOP),
        ("a/Order.kt", "package a\nclass Order\n"),
        ("b/Order.kt", "package b\nclass Order\n"),
    ]);
    let find = |name: &str| found.find(name, None, 0).map(|found| found.path);
    assert_eq!(find("Shop$total$1.run()"), Some(dir.path().join("Shop.kt")));
    assert_eq!(find("Order$total$1.run()"), None, "either of the two");
    // The debugger would have found it: it is of a library.
    assert_eq!(find("Shop.total()"), None);
    assert_eq!(find("Unknown$1.run()"), None);
}

#[test]
fn a_line_after_the_files_last_is_that_of_an_inlined_function() {
    let (dir, found) = stand_ins(&[("Shop.kt", SHOP)]);
    let sent = found.to_send(&dir.path().join("Shop.kt"));
    let is_inlined = |line| found.find("Shop.a()", Some(&sent), line).unwrap().is_inlined;
    assert!(!is_inlined(4));
    assert!(is_inlined(5) && is_inlined(773));
}

#[test]
fn the_folder_goes_with_the_session() {
    let (_dir, found) = stand_ins(&[("Shop.kt", SHOP)]);
    let folder = found.folder.clone().unwrap();
    assert!(folder.is_dir());
    drop(found);
    assert!(!folder.exists());

    let (_dir, found) = stand_ins(&[("Shop.kt", SHOP)]);
    let folder = found.folder.clone().unwrap();
    found.remove_in_background();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while folder.exists() {
        assert!(std::time::Instant::now() < deadline, "still there");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(StandIns::of(Vec::new()).unwrap().folder.is_none(), "none for a project without such files");
}

/// `FOXGARDEN_PROJECT` is a folder of Kotlin files.
#[test]
#[ignore = "a measurement; run with --ignored --nocapture"]
fn the_cost_of_a_real_projects_stand_ins() {
    test_support::install_grammars();
    let root = PathBuf::from(std::env::var_os("FOXGARDEN_PROJECT").expect("FOXGARDEN_PROJECT"));
    let project = fg_core::Project::open(root).unwrap();
    let files = crate::debug_state::files_to_stand_in_for(&project, test_support::languages(), &test_support::languages().build_tool("maven").unwrap());
    let count = files.len();
    let start = std::time::Instant::now();
    let found = StandIns::of(files).unwrap();
    let made = start.elapsed();
    let names = found.real.len();
    let largest = found.sources.iter().max_by_key(|(_, source)| source.lines).map(|(path, _)| path.clone()).unwrap();
    let start = std::time::Instant::now();
    found.to_send(&largest);
    let sent = start.elapsed();
    let start = std::time::Instant::now();
    drop(found);
    println!("{count} files, {names} names: made in {made:?}, {} sent in {sent:?}, removed in {:?}", largest.display(), start.elapsed());
}
