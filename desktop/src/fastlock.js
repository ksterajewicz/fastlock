'use strict';

// Runs the `fastlock` program and parses its JSON output.
// The desktop app contains no encryption logic: it only calls commands.

const { execFile } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const MAX_WORDS = 64;
const MAX_SEPARATOR = 16;

function binaryName() {
  return process.platform === 'win32' ? 'fastlock.exe' : 'fastlock';
}

// Order: FASTLOCK_BIN, a release or debug build in this repository, then PATH.
function findBinary(env = process.env, repoRoot = path.resolve(__dirname, '..', '..')) {
  if (env.FASTLOCK_BIN) {
    return env.FASTLOCK_BIN;
  }
  for (const profile of ['release', 'debug']) {
    const candidate = path.join(repoRoot, 'target', profile, binaryName());
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  return binaryName();
}

// Runs fastlock without a shell. Arguments are passed as an array, so they are
// never interpreted. Resolves to { code, stdout, stderr, json }.
function run(args, { binary = findBinary(), timeoutMs = 30000 } = {}) {
  return new Promise((resolve, reject) => {
    execFile(
      binary,
      args,
      { windowsHide: true, timeout: timeoutMs, maxBuffer: 4 * 1024 * 1024, encoding: 'utf8' },
      (error, stdout, stderr) => {
        if (error && typeof error.code !== 'number') {
          reject(new Error(`Could not run fastlock (${binary}): ${error.message}`));
          return;
        }
        const code = error ? error.code : 0;
        let json = null;
        try {
          json = JSON.parse(stdout);
        } catch {
          // Not every output is JSON; callers check `json` before using it.
        }
        resolve({ code, stdout, stderr, json });
      },
    );
  });
}

function isFilePath(value) {
  return typeof value === 'string' && value.length > 0 && value.length < 32768 && !value.includes('\0');
}

async function inspect(file, options) {
  if (!isFilePath(file)) {
    throw new Error('Choose a file first.');
  }
  // `--` ends the options, so a file name that starts with a dash is safe.
  return run(['inspect', '--json', '--', file], options);
}

// Checks a file in memory. The app never passes a passphrase: `--no-input`
// makes the program fail instead of waiting for a prompt that nobody could
// answer. Files that open with a key file work when the key has no passphrase.
async function verify({ file, keyFile } = {}, options) {
  if (!isFilePath(file)) {
    throw new Error('Choose a file first.');
  }
  if (keyFile !== undefined && keyFile !== null && !isFilePath(keyFile)) {
    throw new Error('The key file path is not valid.');
  }
  const args = ['verify', '--json', '--no-input'];
  if (keyFile) {
    args.push('--key', keyFile);
  }
  args.push('--', file);
  return run(args, { timeoutMs: 10 * 60 * 1000, ...options });
}

function validateSeparator(separator) {
  if (typeof separator !== 'string' || separator.length > MAX_SEPARATOR) {
    return false;
  }
  return !/[\u0000-\u001f\u007f]/.test(separator);
}

async function generatePassphrase({ words = 6, separator = '-' } = {}, options) {
  if (!Number.isInteger(words) || words < 1 || words > MAX_WORDS) {
    throw new Error(`The number of words must be from 1 to ${MAX_WORDS}.`);
  }
  if (!validateSeparator(separator)) {
    throw new Error('The separator is too long or has control characters.');
  }
  // The `=` form keeps an empty or dash-leading separator as one argument.
  return run(['passphrase', '--json', '--words', String(words), `--separator=${separator}`], options);
}

module.exports = { findBinary, run, inspect, verify, generatePassphrase, validateSeparator };
