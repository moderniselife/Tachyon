// Tachyon for Linux: the Tachyon web app in its own window, pointed at the user's server.
// The page plays video itself (Electron's Chromium carries H.264/AAC), so there is no native player here.
const { app, BrowserWindow, Menu, ipcMain, shell } = require('electron');
const fs = require('fs');
const path = require('path');

const configFile = () => path.join(app.getPath('userData'), 'config.json');

function readConfig() {
  try {
    return JSON.parse(fs.readFileSync(configFile(), 'utf8'));
  } catch {
    return {};
  }
}

function writeConfig(c) {
  fs.mkdirSync(path.dirname(configFile()), { recursive: true });
  fs.writeFileSync(configFile(), JSON.stringify(c, null, 2));
}

/** "192.168.1.20" -> "http://192.168.1.20:8790"; an explicit scheme or port is kept (same rule as the Xbox app). */
function normalize(input) {
  let s = String(input || '').trim();
  if (!s) return null;
  if (!s.includes('://')) s = 'http://' + s;
  let u;
  try {
    u = new URL(s);
  } catch {
    return null;
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
  if (u.port) return `${u.protocol}//${u.hostname}:${u.port}`;
  return u.protocol === 'https:' ? `https://${u.hostname}` : `http://${u.hostname}:8790`;
}

/** Every server this app knows (config.servers), including the one from before the list existed (config.server). */
function knownServers() {
  const c = readConfig();
  const list = Array.isArray(c.servers) ? c.servers.slice() : [];
  if (c.server && !list.includes(c.server)) list.push(c.server);
  return list;
}

let win;

function showSetup(message) {
  win.loadFile(path.join(__dirname, 'setup.html'), { query: message ? { message } : {} });
}

function showServer(server) {
  win.loadURL(server + '/');
}

function sameServer(url) {
  const server = readConfig().server;
  if (!server) return false;
  try {
    return new URL(url).origin === new URL(server).origin;
  } catch {
    return false;
  }
}

function createWindow() {
  const saved = readConfig();
  win = new BrowserWindow({
    width: saved.width || 1280,
    height: saved.height || 800,
    minWidth: 640,
    minHeight: 480,
    backgroundColor: '#07080C',
    title: 'Tachyon',
    icon: path.join(__dirname, '..', 'build', 'icon.png'),
    autoHideMenuBar: true,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      sandbox: true,
    },
  });

  win.on('close', () => {
    const [width, height] = win.getSize();
    writeConfig({ ...readConfig(), width, height });
  });

  // Links to other sites (IMDb, trailers) open in the user's browser, not inside the app.
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (!sameServer(url) && /^https?:/.test(url)) shell.openExternal(url);
    return { action: 'deny' };
  });
  win.webContents.on('will-navigate', (e, url) => {
    if (url.startsWith('file:') || sameServer(url)) return;
    e.preventDefault();
    if (/^https?:/.test(url)) shell.openExternal(url);
  });

  // Server unreachable: back to the setup page with the reason, rather than a blank window.
  win.webContents.on('did-fail-load', (_e, code, desc, url, isMainFrame) => {
    if (!isMainFrame || code === -3 /* aborted */ || url.startsWith('file:')) return;
    showSetup(`Couldn't reach ${new URL(url).host}: ${desc}`);
  });

  if (saved.server) showServer(saved.server);
  else showSetup();
}

ipcMain.handle('tachyon:connect', async (_e, input) => {
  const server = normalize(input);
  if (!server) return { error: 'That doesn’t look like a server address.' };
  try {
    const ctrl = new AbortController();
    const t = setTimeout(() => ctrl.abort(), 8000);
    const r = await fetch(server + '/health', { signal: ctrl.signal }).finally(() => clearTimeout(t));
    if (!r.ok) return { error: `The server answered ${r.status}.` };
  } catch (err) {
    return { error: `Couldn’t reach ${server}: ${err.name === 'AbortError' ? 'no answer' : err.message}` };
  }
  const servers = knownServers();
  if (!servers.includes(server)) servers.push(server);
  writeConfig({ ...readConfig(), server, servers });
  showServer(server);
  return { ok: true };
});

ipcMain.handle('tachyon:saved', () => readConfig().server || '');

// The servers list: each server keeps its own sign-in because the web app stores it per server address.
ipcMain.handle('tachyon:servers', () => ({ current: readConfig().server || '', servers: knownServers() }));
ipcMain.handle('tachyon:switch', (_e, server) => {
  if (!knownServers().includes(server)) return { error: 'Unknown server.' };
  writeConfig({ ...readConfig(), server, servers: knownServers() });
  showServer(server);
  return { ok: true };
});
ipcMain.handle('tachyon:remove', async (_e, server) => {
  const c = readConfig();
  const servers = knownServers().filter((s) => s !== server);
  const next = { ...c, servers };
  if (c.server === server) delete next.server;
  writeConfig(next);
  // Signs out of that server only: the page keeps its sign-in per server address.
  try {
    await win.webContents.session.clearStorageData({ origin: new URL(server).origin });
  } catch {
    /* nothing stored for it */
  }
  return { ok: true };
});
ipcMain.handle('tachyon:show-servers', () => showSetup());

// The saved server's posters for the setup page's backdrop (none before a server is known).
ipcMain.handle('tachyon:backdrop', async () => {
  const server = readConfig().server;
  if (!server) return [];
  try {
    const r = await fetch(server + '/api/v1/auth/backdrop', { signal: AbortSignal.timeout(6000) });
    if (!r.ok) return [];
    const j = await r.json();
    return (j.posters || []).map((p) => `${server}${p}?w=360`);
  } catch {
    return [];
  }
});

function changeServer() {
  showSetup();
}

app.whenReady().then(() => {
  Menu.setApplicationMenu(
    Menu.buildFromTemplate([
      {
        label: 'Tachyon',
        submenu: [
          { label: 'Switch server…', click: changeServer },
          { type: 'separator' },
          { role: 'reload' },
          { role: 'togglefullscreen' },
          { role: 'toggleDevTools' },
          { type: 'separator' },
          { role: 'quit' },
        ],
      },
      { role: 'editMenu' },
    ]),
  );
  createWindow();
});

app.on('window-all-closed', () => app.quit());
