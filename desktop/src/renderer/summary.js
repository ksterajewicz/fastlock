'use strict';

// Turns the answer of `fastlock verify --json` into what the page shows.
// It has no access to the page, so it can be tested without a window.

const CHECK_LABELS = {
  checksum_file: 'Checksum file',
  decryption: 'Decryption',
  compression: 'Compression',
  archive: 'Archive',
  inner_checksums: 'Checksums inside',
};

// What each exit code from the documentation means for a person.
const BY_CODE = {
  2: {
    level: 'blocked',
    title: 'A key or a passphrase is missing',
    text:
      'This file cannot be checked without one. Choose a key file that has no passphrase. ' +
      'The app cannot ask for a passphrase yet.',
  },
  3: {
    level: 'fail',
    title: 'Wrong key or passphrase',
    text: 'The key you chose does not open this file.',
  },
  4: {
    level: 'fail',
    title: 'The file is damaged or was changed',
    text: 'The file did not pass authentication. Do not trust it.',
  },
  5: { level: 'error', title: 'File not found', text: 'The file or the key file does not exist.' },
  7: { level: 'error', title: 'Cancelled', text: 'The check was cancelled.' },
};

function summarizeChecks(checks) {
  if (!Array.isArray(checks)) {
    return [];
  }
  return checks.map((check) => ({
    label: CHECK_LABELS[check.id] || String(check.id),
    status: check.status === 'passed' || check.status === 'skipped' ? check.status : 'failed',
    detail: typeof check.detail === 'string' ? check.detail : '',
  }));
}

// The program's own explanation, shown under our text when it has one.
function programMessage(reply) {
  const error = reply && reply.data && reply.data.error;
  return error && typeof error.message === 'string' ? error.message : null;
}

function summarizeVerify(reply) {
  const data = reply && reply.data;
  const checks = summarizeChecks(data && data.checks);

  if (reply && reply.ok) {
    return {
      level: 'ok',
      title: 'The file is intact',
      text: 'Every check passed. Nothing was written to disk.',
      detail: null,
      checks,
      sha256: data && typeof data.sha256 === 'string' ? data.sha256 : null,
    };
  }

  const known = reply && BY_CODE[reply.code];
  if (known) {
    return { ...known, detail: programMessage(reply), checks, sha256: null };
  }

  return {
    level: checks.some((check) => check.status === 'failed') ? 'fail' : 'error',
    title: 'The file could not be verified',
    text: programMessage(reply) || (reply && reply.message) || 'fastlock gave no readable answer.',
    detail: null,
    checks,
    sha256: null,
  };
}

// What the page should say and allow once `fastlock inspect` has looked at the
// chosen file. `needs` is "key" or "passphrase" in the program's own words.
function planVerify(inspectReply, keyFile) {
  if (!inspectReply || !inspectReply.ok || !inspectReply.data) {
    const error = inspectReply && inspectReply.data && inspectReply.data.error;
    return {
      canRun: false,
      hint: (error && error.message) || (inspectReply && inspectReply.message) || 'The file could not be read.',
    };
  }
  const needs = inspectReply.data.needs;
  if (needs === 'passphrase') {
    return {
      canRun: false,
      hint: 'This file is protected by a passphrase. The app cannot ask for one yet, so it cannot be checked here.',
    };
  }
  if (needs === 'key' && !keyFile) {
    return { canRun: false, hint: 'This file opens with a key. Choose a key file below.' };
  }
  return { canRun: true, hint: needs === 'key' ? 'This file opens with a key.' : '' };
}

if (typeof module !== 'undefined') {
  module.exports = { summarizeVerify, planVerify };
}
