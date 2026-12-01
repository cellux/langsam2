//! End-to-end tests for the `langsam` executable.

use std::io::Write;
use std::process::{Command, Stdio};

fn langsam() -> Command {
    Command::new(env!("CARGO_BIN_EXE_langsam"))
}

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn help_lists_options_and_script() {
    let output = langsam().arg("--help").output().expect("run --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("-e"), "help should mention -e:\n{stdout}");
    assert!(
        stdout.contains("SCRIPT"),
        "help should mention SCRIPT:\n{stdout}"
    );
}

#[test]
fn version_prints_name_and_version() {
    let output = langsam().arg("--version").output().expect("run --version");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with("langsam "),
        "unexpected version output: {stdout:?}"
    );
}

#[test]
fn eval_prints_the_result() {
    let output = langsam().args(["-e", "(+ 1 2)"]).output().expect("run -e");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "3");
}

#[test]
fn eval_defn_and_call() {
    let output = langsam()
        .args(["-e", "(do (defn f [x] (* x x)) (f 9))"])
        .output()
        .expect("run -e");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "81");
}

#[test]
fn eval_reports_errors_without_panicking() {
    let output = langsam().args(["-e", "(/ 1 0)"]).output().expect("run -e");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("division by zero"),
        "expected a runtime error, got: {stderr:?}"
    );
    assert!(
        !stderr.contains("panicked"),
        "eval must not panic: {stderr:?}"
    );
}

#[test]
fn script_executes() {
    let output = langsam()
        .arg(fixture("hello.l"))
        .output()
        .expect("run script");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "3");
}

#[test]
fn dump_bytecode_prints_disassembly() {
    let output = langsam()
        .args(["--dump-bytecode", "-e", "(+ 1 2)"])
        .output()
        .expect("run --dump-bytecode");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("function <main>"), "got: {stdout}");
    assert!(stdout.contains("ADD"), "got: {stdout}");
}

#[test]
fn missing_script_reports_read_error() {
    let output = langsam()
        .arg(fixture("does-not-exist.l"))
        .output()
        .expect("run missing script");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot read"),
        "expected a read error, got: {stderr:?}"
    );
}

#[test]
fn unknown_option_exits_two() {
    let output = langsam().arg("--bogus").output().expect("run --bogus");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown option"), "got: {stderr:?}");
}

#[test]
fn repl_prints_prompt_and_evaluates() {
    let mut child = langsam()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn repl");

    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"(+ 1 2)\n")
        .expect("write to repl");

    let output = child.wait_with_output().expect("wait for repl");
    assert!(output.status.success(), "REPL should exit cleanly on EOF");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("langsam> "),
        "REPL should print a prompt, got: {stdout:?}"
    );
    assert!(
        stdout.contains('3'),
        "REPL should print results, got: {stdout:?}"
    );
}

#[test]
fn eval_uncaught_exception_exits_one() {
    let output = langsam()
        .args(["-e", "(throw 'boom)"])
        .output()
        .expect("run -e");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("boom"), "got: {stderr:?}");
}

#[test]
fn script_uncaught_exception_exits_one() {
    let output = langsam()
        .arg(fixture("boom.l"))
        .output()
        .expect("run script");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("script-boom"), "got: {stderr:?}");
}

#[test]
fn repl_evaluates_multiline_input() {
    let mut child = langsam()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn repl");

    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"(+ 1\n 2)\n")
        .expect("write to repl");

    let output = child.wait_with_output().expect("wait for repl");
    assert!(output.status.success(), "REPL should exit cleanly on EOF");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("..."),
        "REPL should prompt for more input: {stdout:?}"
    );
    assert!(
        stdout.contains('3'),
        "REPL should print results, got: {stdout:?}"
    );
}

#[test]
fn ns_require_installs_an_alias() {
    let output = langsam()
        .args([
            "-e",
            "(ns app (:require [langsam.core :as c])) (c/identity 5)",
        ])
        .output()
        .expect("run -e");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "5");
}

#[test]
fn core_library_is_loaded() {
    let output = langsam()
        .args([
            "-e",
            "(list (and true false) (map (fn [x] (* x 2)) [1 2 3]))",
        ])
        .output()
        .expect("run -e");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "(false (2 4 6))"
    );
}

#[test]
fn literate_core_test_script_passes() {
    let path = format!("{}/tests/core_test.l", env!("CARGO_MANIFEST_DIR"));
    let output = langsam().arg(path).output().expect("run core_test.l");
    assert!(
        output.status.success(),
        "core_test.l failed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        ":core-test-passed"
    );
}
