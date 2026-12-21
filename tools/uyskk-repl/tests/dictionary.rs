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
