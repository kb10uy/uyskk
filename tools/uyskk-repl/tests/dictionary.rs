use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn loads_files_with_independent_encodings_and_reports_bad_lines() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_uyskk-repl"))
        .args([
            "--encoding",
            "utf-8",
            "--dict",
            "tests/base.dic",
            "--dict",
            "tests/personal.dic",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"K a n j i SPC\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(r#"candidates: ["感じ", "漢字"], selected: 0"#));
    assert!(stdout.contains(r#"annotation: "personal""#));
    assert!(String::from_utf8(output.stderr).unwrap().contains("personal.dic:1:"));
}

#[test]
fn runs_the_lua_calls_of_a_dictionary_that_names_its_code() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_uyskk-repl"))
        .args([
            "--lua",
            "tests/code.lua",
            "--dict",
            "tests/code.dic",
            "--dict",
            "tests/code.dic",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"K y o u SPC SPC\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let candidates = stdout.lines().find(|line| line.starts_with("candidates: ")).unwrap();
    let date = candidates.strip_prefix(r#"candidates: ["今日", ""#).unwrap();
    let date = date.strip_suffix(r#""], selected: 1"#).unwrap();
    assert!(date.len() == 10 && date.as_bytes()[4] == b'-', "{candidates}");
    assert!(stdout.contains(r#"annotation: "date""#), "{stdout}");
}
