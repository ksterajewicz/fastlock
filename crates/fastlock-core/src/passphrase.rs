//! Word-based passphrases drawn from the operating system's random source.

use zeroize::Zeroizing;

use crate::{Error, ErrorKind, Result, SecretString};

const WORDLIST: &str = include_str!("../wordlists/pl.txt");

/// The largest passphrase the generator accepts.
pub const MAX_PASSPHRASE_WORDS: u16 = 64;

/// A generated secret and the entropy of the independent word draws.
pub struct GeneratedPassphrase {
    pub secret: SecretString,
    pub entropy_bits: f64,
}

/// Draws words uniformly with replacement using the operating system's
/// cryptographic random generator. The separator may be empty and must fit
/// on one line. The passphrase is returned only after every draw succeeds.
pub fn generate_passphrase(word_count: u16, separator: &str) -> Result<GeneratedPassphrase> {
    generate_with(word_count, separator, getrandom::fill)
}

fn generate_with(
    word_count: u16,
    separator: &str,
    mut fill: impl FnMut(&mut [u8]) -> std::result::Result<(), getrandom::Error>,
) -> Result<GeneratedPassphrase> {
    if !(1..=MAX_PASSPHRASE_WORDS).contains(&word_count) {
        return Err(Error::new(
            ErrorKind::Usage,
            format!("--words must be between 1 and {MAX_PASSPHRASE_WORDS}"),
        ));
    }
    if separator
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(Error::new(
            ErrorKind::Usage,
            "--separator must fit on one line and contain no control characters",
        ));
    }

    let words: Vec<_> = WORDLIST.lines().collect();
    let longest_word = words.iter().map(|word| word.len()).max().expect("wordlist");
    let count = usize::from(word_count);
    let mut secret = Zeroizing::new(String::new());
    let capacity = separator
        .len()
        .checked_mul(count - 1)
        .and_then(|bytes| bytes.checked_add(count * longest_word))
        .ok_or_else(passphrase_too_large)?;
    // Reserve before drawing so growth cannot leave a copy of the secret
    // in the old allocation.
    secret
        .try_reserve_exact(capacity)
        .map_err(|_| passphrase_too_large())?;
    for position in 0..word_count {
        let index = random_index(words.len(), &mut fill)?;
        if position != 0 {
            secret.push_str(separator);
        }
        secret.push_str(words[index]);
    }
    Ok(GeneratedPassphrase {
        secret: SecretString::from(secret.as_str()),
        entropy_bits: f64::from(word_count) * (words.len() as f64).log2(),
    })
}

fn passphrase_too_large() -> Error {
    Error::new(ErrorKind::Other, "cannot allocate space for the passphrase")
}

fn random_index(
    len: usize,
    fill: &mut impl FnMut(&mut [u8]) -> std::result::Result<(), getrandom::Error>,
) -> Result<usize> {
    debug_assert!((1..=usize::from(u16::MAX) + 1).contains(&len));
    let mask = len.next_power_of_two() - 1;
    let mut bytes = [0; 2];
    loop {
        fill(&mut bytes).map_err(|_| {
            Error::new(
                ErrorKind::Other,
                "cannot get random bytes from the operating system",
            )
        })?;
        // Each masked value is equally likely. Retry values outside the
        // wordlist so its length need not be a power of two.
        let index = usize::from(u16::from_le_bytes(bytes)) & mask;
        if index < len {
            return Ok(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExposeSecret;

    #[test]
    fn wordlist_is_sorted_ascii_and_prefix_free() {
        let words: Vec<_> = WORDLIST.lines().collect();
        assert_eq!(words.len(), 7776);
        assert!(words.iter().all(|word| {
            !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase())
        }));
        for pair in words.windows(2) {
            assert!(pair[0] < pair[1] && !pair[1].starts_with(pair[0]));
        }
    }

    #[test]
    fn every_index_has_the_same_frequency_across_all_two_byte_samples() {
        let len = WORDLIST.lines().count();
        let start = len as u16;
        let mut samples = (start..=u16::MAX).chain(0..start);
        let mut fill = |bytes: &mut [u8]| {
            bytes.copy_from_slice(&samples.next().expect("unused sample").to_le_bytes());
            Ok(())
        };

        let mut histogram = vec![0; len];
        let samples_per_index = (usize::from(u16::MAX) + 1) / len.next_power_of_two();
        for _ in 0..len * samples_per_index {
            histogram[random_index(len, &mut fill).expect("index")] += 1;
        }
        assert!(histogram.iter().all(|&count| count == samples_per_index));
        assert!(samples.next().is_none());
    }

    #[test]
    fn draws_with_replacement_and_reports_entropy_for_any_separator() {
        let first = WORDLIST.lines().next().expect("first word");
        let last = WORDLIST.lines().last().expect("last word");
        let len = WORDLIST.lines().count();
        for separator in ["", " ", "-", " | "] {
            let mut samples = [u16::MAX, 0, (len - 1) as u16, 0].into_iter();
            let generated = generate_with(3, separator, |bytes| {
                bytes.copy_from_slice(&samples.next().expect("unused sample").to_le_bytes());
                Ok(())
            })
            .expect("passphrase");
            assert!(generated.secret.expose_secret() == [first, last, first].join(separator));
            assert!((generated.entropy_bits - 3.0 * (len as f64).log2()).abs() < 1e-10);
            assert!(samples.next().is_none());
        }
    }

    #[test]
    fn a_source_error_aborts_generation_at_any_draw() {
        // Fail on the first attempt, after a rejected sample, or after a word.
        for samples in [&[][..], &[u16::MAX][..], &[0][..]] {
            let mut samples = samples.iter();
            let result = generate_with(2, "-", |bytes| {
                let sample = samples.next().ok_or(getrandom::Error::UNEXPECTED)?;
                bytes.copy_from_slice(&sample.to_le_bytes());
                Ok(())
            });
            assert!(matches!(result, Err(error) if error.kind() == ErrorKind::Other));
        }
    }

    #[test]
    fn invalid_options_do_not_draw_random_bytes() {
        for (count, separator) in [(0, "-"), (65, "-"), (1, "\n"), (1, "\x1b"), (1, "\u{2028}")] {
            let result = generate_with(count, separator, |_| unreachable!("invalid arguments"));
            assert!(matches!(result, Err(error) if error.kind() == ErrorKind::Usage));
        }
    }
}
