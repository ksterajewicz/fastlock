'use strict';

const test = require('node:test');
const assert = require('node:assert');
const fastlock = require('../src/fastlock');

test('the separator rejects control characters and long text', () => {
  assert.strictEqual(fastlock.validateSeparator('-'), true);
  assert.strictEqual(fastlock.validateSeparator(''), true);
  assert.strictEqual(fastlock.validateSeparator('a\nb'), false);
  assert.strictEqual(fastlock.validateSeparator('x'.repeat(17)), false);
  assert.strictEqual(fastlock.validateSeparator(42), false);
});

test('inspect refuses an empty or invalid path before running anything', async () => {
  await assert.rejects(fastlock.inspect(''), /Choose a file/);
  await assert.rejects(fastlock.inspect('a\0b'), /Choose a file/);
  await assert.rejects(fastlock.inspect(null), /Choose a file/);
});

test('passphrase refuses a word count outside 1 to 64', async () => {
  await assert.rejects(fastlock.generatePassphrase({ words: 0 }), /from 1 to 64/);
  await assert.rejects(fastlock.generatePassphrase({ words: 65 }), /from 1 to 64/);
  await assert.rejects(fastlock.generatePassphrase({ words: 2.5 }), /from 1 to 64/);
});

test('FASTLOCK_BIN overrides the search for the program', () => {
  assert.strictEqual(fastlock.findBinary({ FASTLOCK_BIN: 'C:\\x\\fastlock.exe' }), 'C:\\x\\fastlock.exe');
});

test('passphrase and inspect talk to a real fastlock when one is built', async (t) => {
  const binary = fastlock.findBinary({});
  if (!require('node:fs').existsSync(binary)) {
    t.skip('no fastlock build found');
    return;
  }
  const generated = await fastlock.generatePassphrase({ words: 3, separator: ' ' }, { binary });
  assert.strictEqual(generated.code, 0);
  assert.strictEqual(generated.json.passphrase.split(' ').length, 3);

  const missing = await fastlock.inspect('this-file-does-not-exist.age', { binary });
  assert.strictEqual(missing.code, 5);
  assert.strictEqual(missing.json.error.kind, 'not_found');
});

test('verify refuses a missing file or a bad key path before running anything', async () => {
  await assert.rejects(fastlock.verify({}), /Choose a file/);
  await assert.rejects(fastlock.verify({ file: 'a.age', keyFile: 7 }), /key file path/);
  await assert.rejects(fastlock.verify({ file: 'a\0.age' }), /Choose a file/);
});

test('verify reports what is missing and never asks for a passphrase', async (t) => {
  const fs = require('node:fs');
  const os = require('node:os');
  const path = require('node:path');
  const binary = fastlock.findBinary({});
  if (!fs.existsSync(binary)) {
    t.skip('no fastlock build found');
    return;
  }

  const missing = await fastlock.verify({ file: 'this-file-does-not-exist.age' }, { binary });
  assert.strictEqual(missing.code, 5);

  // Invented data, created now and removed after the test.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fastlock-desktop-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const plain = path.join(dir, 'note.txt');
  const secret = path.join(dir, 'secret.txt');
  fs.writeFileSync(plain, 'invented test data');
  fs.writeFileSync(secret, 'invented-test-passphrase-only');
  const made = await fastlock.run(['encrypt', plain, '-p', '--passphrase-file', secret], { binary });
  assert.strictEqual(made.code, 0);

  const encrypted = fs.readdirSync(dir).find((name) => name.endsWith('.age'));
  const result = await fastlock.verify({ file: path.join(dir, encrypted) }, { binary });
  assert.strictEqual(result.code, 2);
  assert.match(result.json.error.message, /passphrase is needed/);
});

// Needs the official `age` and `age-keygen` programs. Point FASTLOCK_AGE at
// `age`, with `age-keygen` in the same folder. Without them the test is skipped.
test('verify with a real key: success, wrong key and a damaged file', async (t) => {
  const fs = require('node:fs');
  const os = require('node:os');
  const path = require('node:path');
  const { execFileSync } = require('node:child_process');
  const binary = fastlock.findBinary({});
  const age = process.env.FASTLOCK_AGE;
  const keygen = age && path.join(path.dirname(age), process.platform === 'win32' ? 'age-keygen.exe' : 'age-keygen');
  if (!fs.existsSync(binary) || !age || !fs.existsSync(age) || !fs.existsSync(keygen)) {
    t.skip('needs a fastlock build and FASTLOCK_AGE with age-keygen next to it');
    return;
  }

  // Invented data and keys, created now and removed after the test.
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fastlock-desktop-key-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const key = path.join(dir, 'key.txt');
  const other = path.join(dir, 'other.txt');
  execFileSync(keygen, ['-o', key], { stdio: 'ignore' });
  execFileSync(keygen, ['-o', other], { stdio: 'ignore' });
  const recipient = /public key: (\S+)/.exec(fs.readFileSync(key, 'utf8'))[1];
  const plain = path.join(dir, 'note.txt');
  const encrypted = path.join(dir, 'note.txt.age');
  fs.writeFileSync(plain, 'invented test data');
  execFileSync(age, ['-r', recipient, '-o', encrypted, plain]);

  const ok = await fastlock.verify({ file: encrypted, keyFile: key }, { binary });
  assert.strictEqual(ok.code, 0);
  assert.strictEqual(ok.json.checks.find((check) => check.id === 'decryption').status, 'passed');

  const wrong = await fastlock.verify({ file: encrypted, keyFile: other }, { binary });
  assert.strictEqual(wrong.code, 3);

  const bytes = fs.readFileSync(encrypted);
  bytes[bytes.length - 3] ^= 0xff;
  const damaged = path.join(dir, 'damaged.age');
  fs.writeFileSync(damaged, bytes);
  const bad = await fastlock.verify({ file: damaged, keyFile: key }, { binary });
  assert.strictEqual(bad.code, 4);
  assert.strictEqual(bad.json.error.kind, 'damaged');

  const noKey = await fastlock.verify({ file: encrypted }, { binary });
  assert.strictEqual(noKey.code, 2);
});
