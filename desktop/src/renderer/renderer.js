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
