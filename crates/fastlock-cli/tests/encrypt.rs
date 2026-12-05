//! End-to-end tests of `fastlock encrypt` and of the checksum that `verify`
//! prints, run against the built `fastlock` program.
//!
//! The tests that use the official `age` program, or `script` for a
//! terminal, skip themselves when that program is not installed.
//!
//! All passphrases and data are invented and exist only for the duration of a
//! test.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Invented data. Every test checks that it never appears in the output.
const DATA: &[u8] = b"INVENTED-SECRET-VALUE-0123456789";
/// `sha256sum` of [`DATA`].
const DATA_SHA256: &str = "b8f07084c979b2b841850f1fd3cda9e2dcfae95813b10cc7730e76687b357620";
/// An invented passphrase.
const PASSPHRASE: &str = "invented test passphrase";

fn fastlock() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fastlock"));
    command.env("NO_COLOR", "1");
    command
}

fn tool(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// Runs a command with `stdin` as its standard input.
fn run_with_input(mut command: Command, stdin: &[u8]) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin)
        .expect("write stdin");
    child.wait_with_output().expect("wait")
}

fn passphrase_file(dir: &Path) -> PathBuf {
    let path = dir.join("passphrase.txt");
    fs::write(&path, format!("{PASSPHRASE}\n")).expect("write passphrase file");
    path
}

/// Fails the test when the invented data or passphrase shows up in what the
/// program printed.
fn assert_nothing_secret(output: &Output) {
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(
            !text.contains(std::str::from_utf8(DATA).expect("utf-8")),
            "the data was printed: {text}"
        );
        assert!(!text.contains(PASSPHRASE), "the passphrase was printed");
    }
}

fn code(output: &Output) -> i32 {
    output.status.code().expect("exit code")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Decrypts with the official `age` program and its `batchpass` plugin, or
/// returns `None` when they are not installed.
fn age_decrypt(file: &Path) -> Option<Vec<u8>> {
    let age = tool("age")?;
    tool("age-plugin-batchpass")?;
    let output = Command::new(age)
        .args(["-d", "-j", "batchpass"])
        .arg(file)
        .env("AGE_PASSPHRASE", PASSPHRASE)
        .stderr(Stdio::null())
        .output()
        .expect("run age");
    assert!(output.status.success(), "age could not decrypt the file");
    Some(output.stdout)
}

/// Reads the scrypt work factor `N` from the `-> scrypt <salt> N` line in the
/// header of an age file.
fn scrypt_work_factor(file: &Path) -> u8 {
    let data = fs::read(file).expect("read the encrypted file");
    let text = String::from_utf8_lossy(&data);
    let line = text
        .lines()
        .take_while(|line| !line.starts_with("---"))
        .find(|line| line.starts_with("-> scrypt "))
        .expect("an scrypt line in the header");
    let fields: Vec<&str> = line.split(' ').collect();
    assert_eq!(fields.len(), 4, "{line}");
    fields[3].parse().expect("a number")
}

#[test]
fn uses_the_work_factor_of_age_and_reads_it_back() {
    let dir = tempfile::tempdir().expect("temp dir");
    let encrypted = dir.path().join("value.age");

    let mut command = fastlock();
    command
        .args([
            "encrypt",
            "-",
            "-p",
            "--compress",
            "none",
            "--passphrase-file",
        ])
        .arg(passphrase_file(dir.path()))
        .arg("-o")
        .arg(&encrypted);
    let output = run_with_input(command, DATA);
    assert_eq!(code(&output), 0, "{output:?}");
    assert_nothing_secret(&output);

    // 18 is what the official `age` program uses by default. Without a
    // fixed value, the `age` crate would pick one by the speed of the
    // computer, which can be much lower on a slow one.
    assert_eq!(scrypt_work_factor(&encrypted), 18);

    let decrypted = dir.path().join("value.txt");
    let output = fastlock()
        .arg("decrypt")
        .arg(&encrypted)
        .arg("-o")
        .arg(&decrypted)
        .arg("--passphrase-file")
        .arg(passphrase_file(dir.path()))
        .output()
        .expect("run decrypt");
    assert_eq!(code(&output), 0, "{output:?}");
    assert_nothing_secret(&output);
    assert_eq!(fs::read(&decrypted).expect("read"), DATA);

    match age_decrypt(&encrypted) {
        Some(plain) => assert_eq!(plain, DATA),
        None => eprintln!("skipped: age or age-plugin-batchpass is not installed"),
    }
}

#[test]
fn encrypts_a_file_that_age_opens_and_verify_sums() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join("value.txt");
    fs::write(&input, DATA).expect("write");
    let encrypted = dir.path().join("value.txt.age");

    let output = fastlock()
        .args(["encrypt", "-p", "--compress", "none", "--passphrase-file"])
        .arg(passphrase_file(dir.path()))
        .arg(&input)
        .output()
        .expect("run");
    assert_eq!(code(&output), 0, "{output:?}");
    assert_nothing_secret(&output);
    assert!(stdout(&output).contains(&format!("sha256            {DATA_SHA256}")));
    assert!(encrypted.is_file(), "default output name");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&encrypted).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let verified = fastlock()
        .arg("verify")
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(passphrase_file(dir.path()))
        .output()
        .expect("run verify");
    assert_eq!(code(&verified), 0, "{verified:?}");
    assert_nothing_secret(&verified);
    assert!(stdout(&verified).contains(&format!("sha256            {DATA_SHA256}")));

    match age_decrypt(&encrypted) {
        Some(plain) => assert_eq!(plain, DATA),
        None => eprintln!("skipped: age or age-plugin-batchpass is not installed"),
    }
}

#[test]
fn encrypts_standard_input_and_verify_reports_the_sum_in_json() {
    let dir = tempfile::tempdir().expect("temp dir");
    let encrypted = dir.path().join("value.zst.age");

    let mut command = fastlock();
    command
        .args(["encrypt", "-", "-p", "-o"])
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(passphrase_file(dir.path()));
    let output = run_with_input(command, DATA);
    assert_eq!(code(&output), 0, "{output:?}");
    assert_nothing_secret(&output);

    let verified = fastlock()
        .args(["verify", "--json"])
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(passphrase_file(dir.path()))
        .output()
        .expect("run verify");
    assert_eq!(code(&verified), 0, "{verified:?}");
    assert_nothing_secret(&verified);
    let report: serde_json::Value = serde_json::from_slice(&verified.stdout).expect("json");
    assert_eq!(report["sha256"], DATA_SHA256);
    assert_eq!(report["compression"], "zstd");
}

#[test]
fn standard_input_needs_an_output() {
    let mut command = fastlock();
    command.args(["encrypt", "-", "-p", "--no-input"]);
    let output = run_with_input(command, DATA);
    assert_eq!(code(&output), 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("-o <path>"));
    assert_nothing_secret(&output);
}

#[test]
fn never_replaces_an_existing_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let taken = dir.path().join("taken.age");
    fs::write(&taken, b"keep me").expect("write");

    let mut command = fastlock();
    command
        .args(["encrypt", "-", "-p", "-o"])
        .arg(&taken)
        .arg("--passphrase-file")
        .arg(passphrase_file(dir.path()));
    let output = run_with_input(command, DATA);
    assert_eq!(code(&output), 6);
    assert_nothing_secret(&output);
    assert_eq!(fs::read(&taken).expect("read"), b"keep me");
}

#[test]
fn a_wrong_passphrase_prints_nothing_of_the_data() {
    let dir = tempfile::tempdir().expect("temp dir");
    let encrypted = dir.path().join("value.age");
    let mut command = fastlock();
    command
        .args(["encrypt", "-", "-p", "--compress", "none", "-o"])
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(passphrase_file(dir.path()));
    assert_eq!(code(&run_with_input(command, DATA)), 0);

    let wrong = dir.path().join("wrong.txt");
    fs::write(&wrong, "not the passphrase\n").expect("write");
    let output = fastlock()
        .arg("verify")
        .arg(&encrypted)
        .arg("--passphrase-file")
        .arg(&wrong)
        .output()
        .expect("run verify");
    assert_eq!(code(&output), 3);
    assert_nothing_secret(&output);
}

#[test]
fn what_is_not_implemented_says_so() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join("value.txt");
    fs::write(&input, DATA).expect("write");

    let cases: [(&[&str], i32, &str); 5] = [
        (&[], 2, "-p"),
        (&["-p", "--to", "age1example"], 1, "--to"),
        (&["-p", "-a"], 1, "--armor"),
        (&["-p", "--compress", "lzma"], 1, "lzma"),
        (&["-p", "-o", "-"], 1, "standard output"),
    ];
    for (flags, expected, mentions) in cases {
        let output = fastlock()
            .arg("encrypt")
            .arg(&input)
            .args(flags)
            .arg("--no-input")
            .output()
            .expect("run");
        assert_eq!(code(&output), expected, "flags {flags:?}: {output:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains(mentions), "flags {flags:?}: {text}");
        assert_nothing_secret(&output);
    }

    let output = fastlock()
        .arg("encrypt")
        .arg(dir.path())
        .args(["-p", "--no-input", "-o"])
        .arg(dir.path().join("folder.age"))
        .output()
        .expect("run");
    assert_eq!(code(&output), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("folders"));
    assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);
}

/// Runs `command` inside a terminal made by `script`, typing `typed` into it.
/// Returns `None` when `script` is not installed.
fn in_terminal(command: &str, typed: &str) -> Option<Output> {
    let script = tool("script")?;
    let mut run = Command::new(script);
    run.args(["-qec", command, "/dev/null"]);
    Some(run_with_input(run, typed.as_bytes()))
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

#[test]
fn asks_twice_on_the_terminal_and_age_opens_the_result() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join("value.txt");
    fs::write(&input, DATA).expect("write");
    let encrypted = dir.path().join("value.age");
    let program = PathBuf::from(env!("CARGO_BIN_EXE_fastlock"));

    let command = format!(
        "{} encrypt {} -p --compress none -o {}",
        shell_quote(&program),
        shell_quote(&input),
        shell_quote(&encrypted)
    );
    let Some(output) = in_terminal(&command, &format!("{PASSPHRASE}\n{PASSPHRASE}\n")) else {
        eprintln!("skipped: script is not installed");
        return;
    };
    assert_eq!(code(&output), 0, "{output:?}");
    let text = stdout(&output);
    assert!(text.contains("New passphrase for value.age"), "{text}");
    assert!(text.contains("Repeat the passphrase"), "{text}");
    assert!(!text.contains(std::str::from_utf8(DATA).expect("utf-8")));

    // The official program, asked for the passphrase on a terminal.
    if tool("age").is_some() {
        let plain = dir.path().join("plain.txt");
        let command = format!(
            "age -d -o {} {}",
            shell_quote(&plain),
            shell_quote(&encrypted)
        );
        let output = in_terminal(&command, &format!("{PASSPHRASE}\n")).expect("script");
        assert_eq!(code(&output), 0, "{output:?}");
        assert_eq!(fs::read(&plain).expect("read"), DATA);
    }
}

#[test]
fn two_different_passphrases_write_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let input = dir.path().join("value.txt");
    fs::write(&input, DATA).expect("write");
    let encrypted = dir.path().join("value.age");
    let program = PathBuf::from(env!("CARGO_BIN_EXE_fastlock"));

    let command = format!(
        "{} encrypt {} -p -o {}",
        shell_quote(&program),
        shell_quote(&input),
        shell_quote(&encrypted)
    );
    let Some(output) = in_terminal(&command, "invented one\ninvented two\n") else {
        eprintln!("skipped: script is not installed");
        return;
    };
    assert_eq!(code(&output), 2, "{output:?}");
    assert!(!encrypted.exists());
    assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);
}
