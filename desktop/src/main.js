'use strict';

const { app, BrowserWindow, dialog, ipcMain } = require('electron');
const path = require('node:path');
const fastlock = require('./fastlock');

const RENDERER = path.join(__dirname, 'renderer', 'index.html');

function createWindow() {
  const win = new BrowserWindow({
    width: 1080,
    height: 720,
    minWidth: 820,
    minHeight: 560,
    backgroundColor: '#f5f8fc',
    title: 'fastlock',
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });
  win.setMenuBarVisibility(false);

  // The window shows only our own page. It never opens or loads anything else.
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', (event) => event.preventDefault());

  win.loadFile(RENDERER);
  return win;
}

// Only messages the app decided on reach the window, never raw error output.
function toReply(result) {
  if (result.json) {
    return { ok: result.code === 0, code: result.code, data: result.json };
  }
  return { ok: false, code: result.code, data: null, message: 'fastlock gave no readable answer.' };
}

function handle(channel, fn) {
  ipcMain.handle(channel, async (_event, ...args) => {
    try {
      return toReply(await fn(...args));
    } catch (error) {
      return { ok: false, code: null, data: null, message: error.message };
    }
  });
}

app.whenReady().then(() => {
  ipcMain.handle('dialog:pick-file', async (event) => {
    const win = BrowserWindow.fromWebContents(event.sender);
    const result = await dialog.showOpenDialog(win, { properties: ['openFile'] });
    return result.canceled ? null : result.filePaths[0];
  });
  handle('fastlock:inspect', (file) => fastlock.inspect(file));
  handle('fastlock:verify', (request) => fastlock.verify(request));
  handle('fastlock:passphrase', (options) => fastlock.generatePassphrase(options));

  createWindow();
  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) {
      createWindow();
    }
  });
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    app.quit();
  }
});
