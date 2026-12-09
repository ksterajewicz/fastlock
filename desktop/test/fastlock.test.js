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
