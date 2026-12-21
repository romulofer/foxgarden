use super::*;

fn matches(glob: &str, path: &str) -> bool {
    glob_regex(glob).expect("a valid glob").is_match(path)
}

#[test]
fn globs_read_as_the_protocol_says() {
    assert!(matches("**/*.java", "/work/app/src/Main.java"));
    assert!(!matches("**/*.java", "/work/app/src/Main.javax"));
    assert!(matches("**/pom.xml", "/work/pom.xml"));
    assert!(matches("**/{pom.xml,build.gradle,*.gradle.kts}", "/work/core/settings.gradle.kts"));
    assert!(!matches("**/{pom.xml,build.gradle}", "/work/core/build.xml"));
    assert!(matches("**/.settings/*.prefs", "/work/core/.settings/org.eclipse.jdt.core.prefs"));
    assert!(!matches("**/.settings/*.prefs", "/work/core/.settings/deep/x.prefs"), "`*` stays in one folder");
    assert!(matches("**/src/**", "/work/core/src/main/java/A.java"));
    assert!(matches("**/?.kt", "/work/A.kt"));
    assert!(matches("**/[!.]*.kt", "/work/A.kt"));
    assert!(!matches("**/[!.]*.kt", "/work/.A.kt"));
    assert!(matches("**/a+b(1).txt", "/work/a+b(1).txt"), "regex characters are literal");
}

#[test]
fn a_broken_glob_is_dropped() {
    assert!(glob_regex("**/{a,b").is_none());
}

fn filter(field: &str) -> PathFilter {
    PathFilter::parse(field).expect("valid globs").expect("some globs")
}

#[test]
fn a_glob_without_a_slash_matches_at_any_depth() {
    let java = filter("*.java");
    assert!(java.matches("A.java"));
    assert!(java.matches("src/main/java/A.java"));
    assert!(!java.matches("src/A.kt"));
}

#[test]
fn a_folder_takes_in_everything_below_it() {
    let target = filter("target");
    assert!(target.matches("target/classes/A.class"));
    assert!(target.matches("module/target/x.txt"));
    assert!(!target.matches("src/targets.txt"));
    let main = filter("./src/main/");
    assert!(main.matches("src/main/java/A.java"));
    assert!(!main.matches("lib/src/main/A.java"), "a glob with a slash starts at the root");
}

#[test]
fn globs_are_comma_separated_except_inside_braces() {
    let both = filter(" *.kt , docs/** ");
    assert!(both.matches("a/B.kt"));
    assert!(both.matches("docs/x/y.md"));
    assert!(!both.matches("README.md"));
    let braces = filter("*.{kt,kts}");
    assert!(braces.matches("build.gradle.kts"));
    assert!(braces.matches("src/A.kt"));
}

#[test]
fn an_empty_field_filters_nothing_and_a_broken_glob_is_named() {
    assert!(PathFilter::parse(" , ").unwrap().is_none());
    assert_eq!(PathFilter::parse("*.kt, {a").unwrap_err(), "**/{a");
}
