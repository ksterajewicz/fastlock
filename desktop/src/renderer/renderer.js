'use strict';

// The window only shows what fastlock reports. It holds no encryption logic.

const $ = (id) => document.getElementById(id);

function show(id, visible) {
  $(id).hidden = !visible;
}

// ----- Navigation -----------------------------------------------------------

for (const item of document.querySelectorAll('.nav-item[data-screen]')) {
  item.addEventListener('click', () => {
    for (const other of document.querySelectorAll('.nav-item')) {
      other.classList.toggle('active', other === item);
    }
    for (const screen of document.querySelectorAll('.screen')) {
      screen.hidden = screen.id !== `screen-${item.dataset.screen}`;
    }
  });
}

// ----- Inspect --------------------------------------------------------------

function describeRecipient(recipient) {
  return recipient.kind === 'passphrase' ? 'passphrase' : `${recipient.kind} key`;
}

function addRow(list, label, value) {
  const dt = document.createElement('dt');
  const dd = document.createElement('dd');
  dt.textContent = label;
  dd.textContent = value;
  list.append(dt, dd);
}

function formatSize(bytes) {
  const units = ['B', 'KiB', 'MiB', 'GiB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
}

function renderInspect(reply, file) {
  show('inspect-error', false);
  show('inspect-result', false);

  if (!reply.ok) {
    const message = reply.data && reply.data.error ? reply.data.error.message : reply.message;
    $('inspect-error').textContent = message || 'The file could not be inspected.';
    show('inspect-error', true);
    return;
  }

  const info = reply.data;
  const list = $('inspect-list');
  list.replaceChildren();
  $('inspect-name').textContent = file;
  addRow(list, 'Format', info.format || 'not recognized');
  if (info.recipients) {
    addRow(list, 'Opens with', info.recipients.map(describeRecipient).join(', ') || 'unknown');
  }
  if (typeof info.post_quantum === 'boolean') {
    addRow(list, 'Post-quantum', info.post_quantum ? 'yes' : 'no');
  }
  addRow(list, 'Size', formatSize(info.size));
  addRow(list, 'Checksum file', info.checksum_file || 'none');
  show('inspect-result', true);
}

async function inspectFile(file) {
  if (!file) {
    return;
  }
  renderInspect(await window.fastlock.inspect(file), file);
}

$('pick').addEventListener('click', async () => inspectFile(await window.fastlock.pickFile()));

const drop = $('drop');
drop.addEventListener('dragover', (event) => {
  event.preventDefault();
  drop.classList.add('over');
});
drop.addEventListener('dragleave', () => drop.classList.remove('over'));
drop.addEventListener('drop', (event) => {
  event.preventDefault();
  drop.classList.remove('over');
  const file = event.dataTransfer.files[0];
  if (file) {
    inspectFile(window.fastlock.pathForDroppedFile(file));
  }
});

// ----- Passphrase -----------------------------------------------------------

let shownPassphrase = '';

function clearPassphrase() {
  shownPassphrase = '';
  $('passphrase-text').textContent = '';
  show('passphrase-result', false);
}

$('generate').addEventListener('click', async () => {
  show('passphrase-error', false);
  clearPassphrase();

  const reply = await window.fastlock.generatePassphrase({
    words: Number($('words').value),
    separator: $('separator').value,
  });

  if (!reply.ok) {
    const message = reply.data && reply.data.error ? reply.data.error.message : reply.message;
    $('passphrase-error').textContent = message || 'No passphrase could be generated.';
    show('passphrase-error', true);
    return;
  }

  shownPassphrase = reply.data.passphrase;
  $('passphrase-text').textContent = shownPassphrase;
  $('passphrase-entropy').textContent = `About ${reply.data.entropy_bits.toFixed(1)} bits of entropy.`;
  $('passphrase-warning').textContent = reply.data.warning || '';
  show('passphrase-warning', Boolean(reply.data.warning));
  show('passphrase-result', true);
});

$('copy').addEventListener('click', () => navigator.clipboard.writeText(shownPassphrase));
$('clear').addEventListener('click', clearPassphrase);

// ----- Verify ---------------------------------------------------------------

const verifyState = { file: null, keyFile: null, plan: { canRun: false, hint: '' } };

function baseName(filePath) {
  return filePath.split(/[\\/]/).pop();
}

function updateVerifyForm() {
  $('verify-file').textContent = verifyState.file ? baseName(verifyState.file) : 'No file chosen';
  $('verify-key').textContent = verifyState.keyFile ? baseName(verifyState.keyFile) : 'No key file chosen';
  show('verify-clear-key', Boolean(verifyState.keyFile));
  $('verify-hint').textContent = verifyState.plan.hint;
  show('verify-hint', Boolean(verifyState.plan.hint));
  $('verify-run').disabled = !(verifyState.file && verifyState.plan.canRun);
}

// Asks `fastlock inspect` what the file needs, so the page can say so before
// anyone presses Verify. The answer is dropped when another file was chosen
// in the meantime.
async function planForFile(file) {
  const reply = await window.fastlock.inspect(file);
  if (verifyState.file === file) {
    verifyState.inspected = reply;
    verifyState.plan = planVerify(reply, verifyState.keyFile);
    updateVerifyForm();
  }
}

function replanVerify() {
  if (verifyState.inspected) {
    verifyState.plan = planVerify(verifyState.inspected, verifyState.keyFile);
  }
  updateVerifyForm();
}

const CHECK_MARKS = { passed: '✓', skipped: '–', failed: '✗' };

function renderVerify(summary) {
  $('verify-title').textContent = summary.title;
  $('verify-title').className = `status-${summary.level}`;
  $('verify-text').textContent = summary.text;
  $('verify-detail').textContent = summary.detail || '';
  show('verify-detail', Boolean(summary.detail));

  const list = $('verify-checks');
  list.replaceChildren();
  for (const check of summary.checks) {
    const item = document.createElement('li');
    item.className = `check-${check.status}`;
    const mark = document.createElement('span');
    mark.className = 'mark';
    mark.textContent = CHECK_MARKS[check.status];
    const label = document.createElement('strong');
    label.textContent = check.label;
    const detail = document.createElement('span');
    detail.className = 'muted';
    detail.textContent = check.detail;
    item.append(mark, label, detail);
    list.append(item);
  }

  $('verify-sha').textContent = summary.sha256 ? `SHA-256 of the data: ${summary.sha256}` : '';
  show('verify-sha', Boolean(summary.sha256));
  show('verify-result', true);
}

$('verify-pick-file').addEventListener('click', async () => {
  const file = await window.fastlock.pickFile();
  if (file) {
    verifyState.file = file;
    verifyState.inspected = null;
    verifyState.plan = { canRun: false, hint: 'Looking at the file…' };
    show('verify-result', false);
    updateVerifyForm();
    planForFile(file);
  }
});

$('verify-pick-key').addEventListener('click', async () => {
  const keyFile = await window.fastlock.pickFile();
  if (keyFile) {
    verifyState.keyFile = keyFile;
    replanVerify();
  }
});

$('verify-clear-key').addEventListener('click', () => {
  verifyState.keyFile = null;
  replanVerify();
});

$('verify-run').addEventListener('click', async () => {
  $('verify-run').disabled = true;
  $('verify-run').textContent = 'Verifying…';
  try {
    const reply = await window.fastlock.verify({ file: verifyState.file, keyFile: verifyState.keyFile });
    renderVerify(summarizeVerify(reply));
  } finally {
    $('verify-run').textContent = 'Verify';
    updateVerifyForm();
  }
});
