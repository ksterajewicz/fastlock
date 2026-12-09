'use strict';

const test = require('node:test');
const assert = require('node:assert');
const { summarizeVerify, planVerify } = require('../src/renderer/summary');

// The samples below have the shape `fastlock verify --json` and
// `fastlock inspect --json` print, with invented values.
const success = {
  ok: true,
  code: 0,
  data: {
    ok: true,
    checks: [
      { id: 'checksum_file', status: 'skipped', detail: 'no .sha256 file next to the file' },
      { id: 'decryption', status: 'passed', detail: 'authenticated to the last byte, 28 B' },
      { id: 'compression', status: 'passed', detail: 'Zstandard, decompressed without errors' },
      { id: 'archive', status: 'skipped', detail: 'not an archive' },
      { id: 'inner_checksums', status: 'skipped', detail: 'no checksum list inside' },
    ],
    sha256: 'd6a4abfb13180c96ece6beb512b1b0b8ee145176638da46bfea1f22645128b80',
  },
};

function failure(code, kind, message) {
  return { ok: false, code, data: { error: { kind, message, exit_code: code } } };
}

test('a successful check lists every step with a readable name', () => {
  const summary = summarizeVerify(success);
  assert.strictEqual(summary.level, 'ok');
  assert.deepStrictEqual(
    summary.checks.map((check) => check.label),
    ['Checksum file', 'Decryption', 'Compression', 'Archive', 'Checksums inside'],
  );
  assert.strictEqual(summary.checks[1].status, 'passed');
  assert.strictEqual(summary.sha256, success.data.sha256);
  assert.strictEqual(summary.detail, null);
});

test('a missing key is blocked and shows the explanation from the program', () => {
  const summary = summarizeVerify(failure(2, 'usage', 'this file opens with a key. Add --key <path>.'));
  assert.strictEqual(summary.level, 'blocked');
  assert.match(summary.text, /cannot ask for a passphrase/);
  assert.match(summary.detail, /opens with a key/);
});

test('a wrong key and a damaged file are failures that keep the program message', () => {
  const wrong = summarizeVerify(failure(3, 'wrong_key', 'this key does not open the file'));
  assert.strictEqual(wrong.title, 'Wrong key or passphrase');
  assert.strictEqual(wrong.level, 'fail');

  const damaged = summarizeVerify(failure(4, 'damaged', 'the file is damaged or was changed: failed to decrypt'));
  assert.strictEqual(damaged.level, 'fail');
  assert.match(damaged.detail, /failed to decrypt/);
  assert.deepStrictEqual(damaged.checks, []);
});

test('other codes are errors', () => {
  assert.strictEqual(summarizeVerify({ ok: false, code: 5, data: null }).title, 'File not found');
  assert.strictEqual(summarizeVerify({ ok: false, code: 7, data: null }).title, 'Cancelled');
});

test('a failed step is shown as failed even when its status is new to us', () => {
  const summary = summarizeVerify({
    ok: false,
    code: 1,
    data: { checks: [{ id: 'decryption', status: 'weird', detail: 'd' }] },
  });
  assert.strictEqual(summary.checks[0].status, 'failed');
  assert.strictEqual(summary.level, 'fail');
});

test('an answer with no data does not crash', () => {
  const summary = summarizeVerify({ ok: false, code: null, data: null, message: 'No program.' });
  assert.strictEqual(summary.level, 'error');
  assert.strictEqual(summary.text, 'No program.');
  assert.deepStrictEqual(summary.checks, []);
});

test('the plan blocks a passphrase file and asks for a key when one is needed', () => {
  const inspected = (needs) => ({ ok: true, code: 0, data: { format: 'age', needs } });

  const byPassphrase = planVerify(inspected('passphrase'), null);
  assert.strictEqual(byPassphrase.canRun, false);
  assert.match(byPassphrase.hint, /passphrase/);

  assert.strictEqual(planVerify(inspected('key'), null).canRun, false);
  assert.strictEqual(planVerify(inspected('key'), 'key.txt').canRun, true);
});

test('the plan shows the program message when the file cannot be read', () => {
  const plan = planVerify(failure(5, 'not_found', 'cannot open the file'), null);
  assert.strictEqual(plan.canRun, false);
  assert.strictEqual(plan.hint, 'cannot open the file');
  assert.strictEqual(planVerify(null, null).canRun, false);
});
