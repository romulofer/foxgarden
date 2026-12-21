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
