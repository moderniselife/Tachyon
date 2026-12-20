// Only the setup page uses this: connect to a server, and read the one saved before.
const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('tachyonDesktop', {
  platform: 'linux',
  connect: (server) => ipcRenderer.invoke('tachyon:connect', server),
  saved: () => ipcRenderer.invoke('tachyon:saved'),
  backdrop: () => ipcRenderer.invoke('tachyon:backdrop'),
  servers: () => ipcRenderer.invoke('tachyon:servers'),
  switchTo: (server) => ipcRenderer.invoke('tachyon:switch', server),
  remove: (server) => ipcRenderer.invoke('tachyon:remove', server),
  // the web app's "Switch server" row
  showServers: () => ipcRenderer.invoke('tachyon:show-servers'),
});
