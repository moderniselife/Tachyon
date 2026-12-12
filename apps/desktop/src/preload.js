// Only the setup page uses this: connect to a server, and read the one saved before.
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('tachyonDesktop', {
  platform: 'linux',
  connect: (server) => ipcRenderer.invoke('tachyon:connect', server),
  saved: () => ipcRenderer.invoke('tachyon:saved'),
  backdrop: () => ipcRenderer.invoke('tachyon:backdrop'),
});
