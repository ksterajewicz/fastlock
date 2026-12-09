'use strict';

// The only bridge between the window and the main process. It exposes a few
// named functions and nothing else: no Node.js, no file system, no shell.

const { contextBridge, ipcRenderer, webUtils } = require('electron');

contextBridge.exposeInMainWorld('fastlock', {
  pickFile: () => ipcRenderer.invoke('dialog:pick-file'),
  pathForDroppedFile: (file) => webUtils.getPathForFile(file),
  inspect: (file) => ipcRenderer.invoke('fastlock:inspect', file),
  verify: (request) => ipcRenderer.invoke('fastlock:verify', request),
  generatePassphrase: (options) => ipcRenderer.invoke('fastlock:passphrase', options),
});
