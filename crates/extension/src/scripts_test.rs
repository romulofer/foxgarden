use super::*;

#[test]
fn a_script_names_its_interpreter_in_its_first_line() {
    for (line, name) in [
        ("#!/bin/sh", "sh"),
        ("#!/bin/bash -eu\necho", "bash"),
        ("#! /usr/bin/env python3.12", "python"),
        ("#!/usr/bin/env -S FOO=1 node --no-warnings\r\n", "node"),
        ("#!/usr/bin/lua5.4", "lua"),
        ("\u{feff}#!C:\\tools\\bash.exe", "bash"),
    ] {
        assert_eq!(script_interpreter(line), Some(name), "{line}");
    }
    for line in ["", "#!", "#!/usr/bin/env", "# !/bin/sh", "echo\n#!/bin/sh"] {
        assert_eq!(script_interpreter(line), None, "{line}");
    }
}

#[test]
fn a_file_with_an_extension_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["deploy", "deploy.txt"] {
        std::fs::write(dir.path().join(name), "#!/bin/zsh\n").unwrap();
    }
    assert_eq!(interpreter_of_file(&dir.path().join("deploy")).as_deref(), Some("zsh"));
    assert_eq!(interpreter_of_file(&dir.path().join("deploy.txt")), None);
    assert_eq!(interpreter_of_file(dir.path()), None);
}
