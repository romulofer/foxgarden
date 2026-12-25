//! Pausing on exceptions.

use super::{POM, Session};

/// Throws one that it catches (line 6), one that is the JDK's own affair
/// (line 11), and one that nothing catches (line 14), in a thread's end.
const THROWS: &str = r#"package com.example;

public class Main {
    static int number(String text) {
        try {
            return Integer.parseInt(text);
        } catch (NumberFormatException e) {
            return 0;
        }
    }
    public static void main(String[] args) throws Exception {
        try { Class.forName("nowhere.Nothing"); } catch (ClassNotFoundException e) { System.out.println("no class"); }
        System.out.println("number " + number("x"));
        System.out.println("number " + number("y"));
        java.util.Optional.empty().orElseThrow(() -> new IllegalStateException("nothing \"there\""));
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_pauses_on_the_exceptions_chosen() {
    let main = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (main, THROWS)], main, 0);
    session.doc.breakpoints.clear();
    session.exceptions = vec!["caught", "uncaught"];
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    // Thrown in the JDK, shown where the project called it.
    session.wait_for_pause_at(5);
    session.wait_for_variable("text");
    assert_eq!(session.debug.exception(), Some("java.lang.NumberFormatException: For input string: \"x\""));
    assert!(session.debug.selected_frame() > 0 && session.debug.call_stack()[0].name.contains("Integer.parseInt"), "{}", session.debug.call_stack()[0].name);
    assert_eq!(session.evaluate("text.length()").unwrap().value, "1");
    assert!(session.build.output().contains("no class"), "passed over");

    session.exceptions = vec!["uncaught"];
    session.frame();
    session.wait("the server's answer", |s| s.debug.knows_what_to_pause_on());
    session.debug.continue_();
    session.wait_for_pause_at(14);
    assert_eq!(session.debug.exception().map(|told| told.is_empty()), Some(true), "still to be told");
    session.wait("what it is", |s| s.debug.exception().is_some_and(|told| !told.is_empty()));
    assert_eq!(session.debug.exception(), Some("java.lang.IllegalStateException: nothing \"there\""));
    session.continue_to_the_end();
    assert_eq!(session.build.output().matches("number 0").count(), 2, "{}", session.build.output());
}

/// Throws a JDK one in the JDK, two of its own, one of them only through the
/// class it extends, and catches all.
const THROWS_ITS_OWN: &str = r#"package com.example;

public class Main {
    static class Lost extends RuntimeException { }
    static class LostLine extends Lost { }
    static void run(Runnable step) {
        try { step.run(); } catch (RuntimeException e) { System.out.println("caught " + e.getClass().getSimpleName()); }
    }
    static void read() {
        try {
            new java.io.FileInputStream("/nowhere/at-all");
        } catch (java.io.IOException e) { System.out.println("no file"); }
    }
    public static void main(String[] args) {
        run(() -> Integer.parseInt("x"));
        run(() -> { throw new LostLine(); });
        read();
        run(() -> Integer.parseInt("y"));
        run(() -> { throw new IllegalStateException(); });
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_pauses_on_the_classes_of_exceptions_chosen() {
    let main = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (main, THROWS_ITS_OWN)], main, 0);
    session.doc.breakpoints.clear();
    session.exceptions = vec!["caught", "uncaught"];
    session.exception_classes = vec!["com.example.Main.Lost", "java.io.FileNotFoundException"];
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    // One that extends a class chosen, which was not loaded when it was.
    session.wait_for_pause_at(15);
    session.wait("what it is", |s| s.debug.exception().is_some_and(|told| told.contains("LostLine")));
    assert!(session.build.output().contains("caught NumberFormatException"), "passed over");

    // Thrown by the JDK in one of its own classes.
    session.debug.continue_();
    session.wait_for_pause_at(10);
    session.wait("what it is", |s| s.debug.exception().is_some_and(|told| told.contains("FileNotFoundException")));

    session.exception_classes = vec!["java.lang.IllegalStateException"];
    session.frame();
    session.wait("the server's answer", |s| s.debug.knows_what_to_pause_on());
    session.debug.continue_();
    session.wait_for_pause_at(18);
    session.continue_to_the_end();
    assert_eq!(session.build.output().matches("caught NumberFormatException").count(), 2, "{}", session.build.output());
}
