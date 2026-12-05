//! The write side of fastlock: compress and encrypt one stream into an age
//! file protected by a passphrase.
//!
//! The encryption itself is done by the `age` crate, and the compression by
//! the `zstd` crate. This module only connects them, writes the result safely,
//! and checks it before it is moved into place.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use age::secrecy::SecretString;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::checksums::HashWriter;
use crate::error::{Error, ErrorKind, Result};
use crate::extract;
use crate::native;
use crate::ops::Compression;
use crate::progress::{Control, Stage};

/// The size of the copy buffer.
const BUFFER: usize = 64 * 1024;

/// How often progress is reported, in bytes.
const REPORT_EVERY: u64 = 256 * 1024;

/// The scrypt work factor of a new file, as a power of two: `N = 2^18`. It
/// is the default of the official `age` program. The `age` crate would
/// otherwise pick the factor that takes about one second on the computer at
/// hand, which on a slow computer is far lower and makes the passphrase
/// cheaper to guess. A fixed value also stays within the limit of 22 that
/// fastlock and the `age` program accept when they decrypt.
const WORK_FACTOR: u8 = 18;

/// Where the data to encrypt comes from.
pub enum Source<'a> {
    /// A file on disk.
    File(&'a Path),
    /// An open stream, such as standard input. Its size is not known.
    Stream(&'a mut (dyn Read + 'a)),
}

/// The result of [`encrypt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EncryptReport {
    /// Where the encrypted file was written.
    pub output: PathBuf,
    /// How the data was compressed before encryption.
    pub compression: Compression,
    /// The number of bytes read from the source.
    pub plaintext_size: u64,
    /// The size of the encrypted file in bytes.
    pub encrypted_size: u64,
    /// The SHA-256 checksum of the data that was read, as lowercase
    /// hexadecimal digits. The same as `sha256sum` prints for the source.
    pub sha256: String,
}

/// Suggests where to write the result of encrypting `path`: the same place,
/// with `.zst.age` added to the name, or `.age` without compression.
pub fn default_encrypt_output(path: &Path, compression: Compression) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "output".into());
    name.push(match compression {
        Compression::Zstd => ".zst.age",
        Compression::None => ".age",
    });
    path.with_file_name(name)
}

/// Compresses and encrypts the data from `source` into a new age file at
/// `output`, protected by `passphrase`.
///
/// - `output` must not exist. It is never replaced.
/// - The result is written into a temporary file next to `output`, readable
///   by its owner only. Before it is moved into place, it is decrypted again
///   in memory and compared with what was read. A failure, or a cancelled
///   run, leaves nothing behind.
/// - With [`Compression::None`] the result is a plain age file that the
///   official `age` program opens directly.
///
/// The passphrase is stretched with scrypt at work factor 18, the default of
/// the official `age` program, on every computer.
///
/// Nothing from the data appears in an error message.
pub fn encrypt(
    source: Source<'_>,
    passphrase: &SecretString,
    output: &Path,
    compression: Compression,
    control: Control<'_>,
) -> Result<EncryptReport> {
    encrypt_with_work_factor(
        source,
        passphrase,
        output,
        compression,
        WORK_FACTOR,
        control,
    )
}

/// [`encrypt`] with a given scrypt work factor. Only the tests of this module
/// pass a lower one, to stay fast.
fn encrypt_with_work_factor(
    source: Source<'_>,
    passphrase: &SecretString,
    output: &Path,
    compression: Compression,
    work_factor: u8,
    control: Control<'_>,
) -> Result<EncryptReport> {
    refuse_existing(output)?;

    let mut opened: File;
    let (reader, total, label): (&mut dyn Read, Option<u64>, String) = match source {
        Source::File(path) => {
            let metadata = source_metadata(path)?;
            opened = File::open(path).map_err(|e| Error::io("open", path, e))?;
            let total = metadata.is_file().then_some(metadata.len());
            (&mut opened, total, path.display().to_string())
        }
        Source::Stream(stream) => (stream, None, "the input".to_string()),
    };

    let mut partial = Partial::create(output)?;
    control.progress.stage(Stage::Encrypt);
    let file = partial
        .file
        .take()
        .ok_or_else(|| Error::new(ErrorKind::Other, "the temporary file was already used"))?;
    let mut recipient = age::scrypt::Recipient::new(passphrase.clone());
    recipient.set_work_factor(work_factor);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .map_err(|e| Error::new(ErrorKind::Other, format!("cannot encrypt: {e}")))?;
    let sealed = encryptor.wrap_output(file).map_err(write_error)?;

    let (file, sha256, plaintext_size) = match compression {
        Compression::Zstd => {
            let mut encoder =
                zstd::stream::write::Encoder::new(sealed, zstd::DEFAULT_COMPRESSION_LEVEL)
                    .map_err(write_error)?;
            let (sha256, size) = pump(reader, &mut encoder, total, &label, control)?;
            let sealed = encoder.finish().map_err(write_error)?;
            (sealed.finish().map_err(write_error)?, sha256, size)
        }
        Compression::None => {
            let mut sealed = sealed;
            let (sha256, size) = pump(reader, &mut sealed, total, &label, control)?;
            (sealed.finish().map_err(write_error)?, sha256, size)
        }
    };
    file.sync_all().map_err(write_error)?;
    drop(file);

    control.progress.stage(Stage::Decrypt);
    let check = read_back(
        &partial.path,
        passphrase,
        compression,
        plaintext_size,
        control,
    )?;
    if check != (sha256.clone(), plaintext_size) {
        return Err(Error::new(
            ErrorKind::Damaged,
            "the encrypted result did not decrypt to the same data. Nothing was written.",
        ));
    }

    control.progress.stage(Stage::Finish);
    if control.cancel.is_cancelled() {
        return Err(Error::cancelled());
    }
    let encrypted_size = fs::metadata(&partial.path)
        .map_err(|e| Error::io("check", &partial.path, e))?
        .len();
    partial.place(output)?;

    Ok(EncryptReport {
        output: output.to_path_buf(),
        compression,
        plaintext_size,
        encrypted_size,
        sha256,
    })
}

/// Checks the paths before anything is asked for or read: the source exists
/// and is not a folder, and the output does not exist. `source` is `None`
/// when the data comes from a stream. [`encrypt`] checks the same again.
pub fn check_encrypt_paths(source: Option<&Path>, output: &Path) -> Result<()> {
    if let Some(path) = source {
        source_metadata(path)?;
    }
    refuse_existing(output)
}

fn source_metadata(path: &Path) -> Result<fs::Metadata> {
    let metadata = fs::metadata(path).map_err(|e| Error::io("open", path, e))?;
    if metadata.is_dir() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!(
                "{} is a folder. Encrypting folders is not implemented yet.",
                path.display()
            ),
        ));
    }
    Ok(metadata)
}

/// Refuses an output that exists, whatever it is.
fn refuse_existing(output: &Path) -> Result<()> {
    match fs::symlink_metadata(output) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io("check", output, e)),
        Ok(_) => Err(already_exists(output)),
    }
}

fn already_exists(output: &Path) -> Error {
    Error::new(
        ErrorKind::Refused,
        format!(
            "{} already exists. encrypt never replaces a file; choose another output.",
            output.display()
        ),
    )
}

/// Copies the source into `sink` to its end, hashing what it reads. Returns
/// the checksum and the number of bytes.
fn pump(
    reader: &mut dyn Read,
    sink: &mut dyn Write,
    total: Option<u64>,
    label: &str,
    control: Control<'_>,
) -> Result<(String, u64)> {
    let mut hasher = HashWriter::new();
    let mut buf = Zeroizing::new(vec![0u8; BUFFER]);
    let mut done = 0u64;
    let mut reported = 0u64;
    loop {
        if control.cancel.is_cancelled() {
            return Err(Error::cancelled());
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(
                    Error::new(ErrorKind::Other, format!("cannot read {label}: {e}"))
                        .with_source(e),
                )
            }
        };
        let chunk = &buf[..n];
        // Writing to the hasher cannot fail.
        let _ = hasher.write_all(chunk);
        sink.write_all(chunk).map_err(write_error)?;
        done += n as u64;
        if done - reported >= REPORT_EVERY {
            reported = done;
            control.progress.advance(done, total);
        }
    }
    control.progress.advance(done, total);
    sink.flush().map_err(write_error)?;
    Ok(hasher.finish())
}

/// Decrypts the written file in memory and returns the checksum and size of
/// what comes out.
fn read_back(
    path: &Path,
    passphrase: &SecretString,
    compression: Compression,
    expected: u64,
    control: Control<'_>,
) -> Result<(String, u64)> {
    let file = File::open(path).map_err(|e| Error::io("open", path, e))?;
    let plain = native::passphrase_reader(file, passphrase)?;
    let mut plain: Box<dyn Read> = match compression {
        Compression::Zstd => Box::new(zstd::stream::read::Decoder::new(plain).map_err(damaged)?),
        Compression::None => plain,
    };

    let mut hasher = HashWriter::new();
    let mut buf = Zeroizing::new(vec![0u8; BUFFER]);
    let mut done = 0u64;
    let mut reported = 0u64;
    loop {
        if control.cancel.is_cancelled() {
            return Err(Error::cancelled());
        }
        let n = match plain.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(damaged(e)),
        };
        let _ = hasher.write_all(&buf[..n]);
        done += n as u64;
        if done - reported >= REPORT_EVERY {
            reported = done;
            control.progress.advance(done, Some(expected));
        }
    }
    control.progress.advance(done, Some(expected));
    Ok(hasher.finish())
}

fn damaged(err: io::Error) -> Error {
    Error::new(
        ErrorKind::Damaged,
        format!("the encrypted result could not be read back: {err}. Nothing was written."),
    )
    .with_source(err)
}

fn write_error(err: io::Error) -> Error {
    Error::new(ErrorKind::Other, format!("cannot write the output: {err}")).with_source(err)
}

/// The temporary file that receives the encrypted data.
///
/// It is removed when this value is dropped, unless it was moved into place.
struct Partial {
    path: PathBuf,
    file: Option<File>,
    placed: bool,
}

impl Partial {
    /// Creates the temporary file next to `output`, readable by its owner
    /// only.
    fn create(output: &Path) -> Result<Self> {
        let parent = match output.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "output".to_string());
        let path = parent.join(format!(".{name}.fastlock-partial-{}", std::process::id()));
        let file =
            extract::create_private_file(&path).map_err(|e| Error::io("create", &path, e))?;
        Ok(Partial {
            path,
            file: Some(file),
            placed: false,
        })
    }

    /// Moves the finished file to `output`, without ever replacing a file
    /// that appeared there in the meantime.
    fn place(&mut self, output: &Path) -> Result<()> {
        // A hard link fails when the target exists, so it cannot replace
        // anything. The temporary name is removed on drop.
        match fs::hard_link(&self.path, output) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(already_exists(output));
            }
            Err(_) => {
                // Some file systems have no hard links. Check, then rename.
                refuse_existing(output)?;
                fs::rename(&self.path, output).map_err(|e| Error::io("create", output, e))?;
                self.placed = true;
            }
        }
        if let Some(parent) = output.parent() {
            if !parent.as_os_str().is_empty() {
                extract::sync_dir(parent);
            }
        }
        Ok(())
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        self.file.take();
        if !self.placed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::{CancelToken, NoProgress};

    /// A low work factor that keeps these tests fast. The end-to-end tests of
    /// the `fastlock` program check the real one.
    const TEST_WORK_FACTOR: u8 = 10;

    /// [`super::encrypt`] with [`TEST_WORK_FACTOR`].
    fn encrypt(
        source: Source<'_>,
        passphrase: &SecretString,
        output: &Path,
        compression: Compression,
        control: Control<'_>,
    ) -> Result<EncryptReport> {
        encrypt_with_work_factor(
            source,
            passphrase,
            output,
            compression,
            TEST_WORK_FACTOR,
            control,
        )
    }

    /// Reads the work factor from the `-> scrypt <salt> N` line of a header.
    fn work_factor_of(path: &Path) -> u8 {
        let data = fs::read(path).expect("read");
        let text = String::from_utf8_lossy(&data);
        let line = text
            .lines()
            .find(|line| line.starts_with("-> scrypt "))
            .expect("scrypt line");
        line.rsplit(' ')
            .next()
            .expect("field")
            .parse()
            .expect("number")
    }

    fn passphrase() -> SecretString {
        SecretString::from("invented test passphrase".to_string())
    }

    fn decrypt_all(path: &Path, compression: Compression) -> Vec<u8> {
        let file = File::open(path).expect("open");
        let plain = native::passphrase_reader(file, &passphrase()).expect("decrypt");
        let mut plain: Box<dyn Read> = match compression {
            Compression::Zstd => Box::new(zstd::stream::read::Decoder::new(plain).expect("zstd")),
            Compression::None => plain,
        };
        let mut out = Vec::new();
        plain.read_to_end(&mut out).expect("read");
        out
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .expect("list")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn suggests_an_output_name() {
        assert_eq!(
            default_encrypt_output(Path::new("/tmp/notes.txt"), Compression::Zstd),
            PathBuf::from("/tmp/notes.txt.zst.age")
        );
        assert_eq!(
            default_encrypt_output(Path::new("notes.txt"), Compression::None),
            PathBuf::from("notes.txt.age")
        );
    }

    #[test]
    fn encrypts_a_stream_and_reports_its_checksum() {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("abc.zst.age");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        let mut input: &[u8] = b"abc";

        let report = encrypt(
            Source::Stream(&mut input),
            &passphrase(),
            &output,
            Compression::Zstd,
            Control::new(&progress, &cancel),
        )
        .expect("encrypt");
        assert_eq!(report.plaintext_size, 3);
        assert_eq!(
            report.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            report.encrypted_size,
            fs::metadata(&output).expect("meta").len()
        );
        assert_eq!(decrypt_all(&output, Compression::Zstd), b"abc");
        assert_eq!(names_in(dir.path()), vec!["abc.zst.age"]);
        assert_eq!(work_factor_of(&output), TEST_WORK_FACTOR);
    }

    #[cfg(unix)]
    #[test]
    fn the_result_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir");
        let input = dir.path().join("notes.txt");
        fs::write(&input, b"invented notes").expect("write");
        let output = dir.path().join("notes.txt.age");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        encrypt(
            Source::File(&input),
            &passphrase(),
            &output,
            Compression::None,
            Control::new(&progress, &cancel),
        )
        .expect("encrypt");
        let mode = fs::metadata(&output).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(decrypt_all(&output, Compression::None), b"invented notes");
    }

    #[test]
    fn never_replaces_an_existing_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("taken.age");
        fs::write(&output, b"keep me").expect("write");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        let mut input: &[u8] = b"new data";

        let err = encrypt(
            Source::Stream(&mut input),
            &passphrase(),
            &output,
            Compression::None,
            Control::new(&progress, &cancel),
        )
        .expect_err("must refuse");
        assert_eq!(err.kind(), ErrorKind::Refused);
        assert!(!err.message().contains("new data"));
        assert_eq!(fs::read(&output).expect("read"), b"keep me");
        assert_eq!(names_in(dir.path()), vec!["taken.age"]);
    }

    #[test]
    fn a_hard_link_never_replaces_a_file_that_appeared_later() {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("late.age");
        let mut partial = Partial::create(&output).expect("partial");
        fs::write(&output, b"appeared later").expect("write");
        let err = partial.place(&output).expect_err("must refuse");
        assert_eq!(err.kind(), ErrorKind::Refused);
        drop(partial);
        assert_eq!(fs::read(&output).expect("read"), b"appeared later");
        assert_eq!(names_in(dir.path()), vec!["late.age"]);
    }

    #[test]
    fn a_folder_is_not_encrypted_yet() {
        let dir = tempfile::tempdir().expect("temp dir");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        let err = encrypt(
            Source::File(dir.path()),
            &passphrase(),
            &dir.path().join("folder.age"),
            Compression::None,
            Control::new(&progress, &cancel),
        )
        .expect_err("folder");
        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert!(names_in(dir.path()).is_empty());
    }

    #[test]
    fn a_missing_source_is_not_found() {
        let dir = tempfile::tempdir().expect("temp dir");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        let err = encrypt(
            Source::File(&dir.path().join("missing.txt")),
            &passphrase(),
            &dir.path().join("missing.txt.age"),
            Compression::None,
            Control::new(&progress, &cancel),
        )
        .expect_err("missing");
        assert_eq!(err.kind(), ErrorKind::NotFound);
        assert!(names_in(dir.path()).is_empty());
    }

    #[test]
    fn a_cancelled_run_leaves_nothing_behind() {
        let dir = tempfile::tempdir().expect("temp dir");
        let output = dir.path().join("cancelled.age");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        cancel.cancel();
        let mut input: &[u8] = b"abc";
        let err = encrypt(
            Source::Stream(&mut input),
            &passphrase(),
            &output,
            Compression::None,
            Control::new(&progress, &cancel),
        )
        .expect_err("cancelled");
        assert_eq!(err.kind(), ErrorKind::Cancelled);
        assert!(names_in(dir.path()).is_empty());
    }

    #[test]
    fn a_failing_source_names_no_data() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("device gone"))
            }
        }
        let dir = tempfile::tempdir().expect("temp dir");
        let progress = NoProgress;
        let cancel = CancelToken::new();
        let mut input = Broken;
        let err = encrypt(
            Source::Stream(&mut input),
            &passphrase(),
            &dir.path().join("broken.age"),
            Compression::Zstd,
            Control::new(&progress, &cancel),
        )
        .expect_err("broken");
        assert_eq!(err.message(), "cannot read the input: device gone");
        assert!(names_in(dir.path()).is_empty());
    }
}
