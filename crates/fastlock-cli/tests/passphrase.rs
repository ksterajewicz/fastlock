//! Test the command's output and use a generated passphrase with encrypt.

use std::fs;
use std::io::Write;
use std::process::{Command, Output};

fn fastlock() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fastlock"))
}

fn generate(args: &[&str]) -> Output {
    fastlock()
        .arg("passphrase")
        .args(args)
        .output()
        .expect("start passphrase command")
}

#[test]
fn prints_six_words_and_their_strength() {
    let output = generate(&[]);
    assert!(output.status.success());
    let text = std::str::from_utf8(&output.stdout).expect("text");
    let phrase = text.strip_suffix('\n').expect("one line");
    assert_eq!(phrase.split('-').count(), 6);
    assert!(phrase
        .split('-')
        .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase())));
    let stderr = std::str::from_utf8(&output.stderr).expect("text");
    assert!(stderr == "≈ 77.5 bits\n", "expected only entropy on stderr");
    assert!(!stderr.contains(phrase));
}

#[test]
fn json_honors_the_separator_and_warns_for_short_phrases() {
    let output = generate(&["--json", "--words", "3", "--separator= | "]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    let phrase = report["passphrase"].as_str().expect("passphrase");
    assert_eq!(phrase.split(" | ").count(), 3);
    let bits = report["entropy_bits"].as_f64().expect("entropy");
    assert!((bits - 3.0 * 7776_f64.log2()).abs() < 1e-10);
    assert!(report["warning"]
        .as_str()
        .expect("warning")
        .contains("five"));
}

#[test]
fn warning_goes_to_stderr_in_text_mode_and_quiet_suppresses_output() {
    let output = generate(&["--words", "1"]);
    assert!(output.status.success());
    let stderr = std::str::from_utf8(&output.stderr).expect("text");
    assert!(
        stderr == "≈ 12.9 bits\nfastlock: warning: Use at least five words to protect encrypted files.\n",
        "expected only entropy and the warning on stderr"
    );

    let quiet = generate(&["--quiet", "--words", "1"]);
    assert!(quiet.status.success());
    assert!(quiet.stdout.is_empty() && quiet.stderr.is_empty());
}

#[test]
fn invalid_options_exit_with_usage_and_no_secret_even_with_json() {
    for args in [
        ["--json", "--words", "0"],
        ["--json", "--words", "65"],
        ["--json", "--words", "many"],
        ["--json", "--separator", "\n"],
    ] {
        let output = generate(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn generated_stdout_can_be_read_by_encrypt_and_verify() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let mut secret = tempfile::NamedTempFile::new_in(dir.path()).expect("private temporary file");
    let generated = generate(&[]);
    assert!(generated.status.success());
    secret
        .write_all(&generated.stdout)
        .expect("write passphrase file");

    let input = dir.path().join("notes.txt");
    let encrypted = dir.path().join("notes.age");
    fs::write(&input, b"invented sample data").expect("write input");
    let output = fastlock()
        .args(["encrypt", "-p", "--compress", "none", "-o"])
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(secret.path())
        .arg(&input)
        .output()
        .expect("encrypt");
    assert!(
        output.status.success(),
        "encrypt exit status: {}",
        output.status
    );

    let verified = fastlock()
        .arg("verify")
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(secret.path())
        .output()
        .expect("verify");
    assert!(
        verified.status.success(),
        "verify exit status: {}",
        verified.status
    );
    let phrase = std::str::from_utf8(&generated.stdout)
        .expect("text")
        .trim_end();
    for stream in [
        &output.stdout,
        &output.stderr,
        &verified.stdout,
        &verified.stderr,
    ] {
        assert!(!String::from_utf8_lossy(stream).contains(phrase));
    }
}
