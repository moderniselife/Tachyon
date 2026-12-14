// Usage: node scripts/admin-shots.mjs   (mock dev server; writes screenshots/admin-*.png)
import { chromium } from 'playwright';
import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.join(root, 'screenshots');
mkdirSync(out, { recursive: true });
const PORT = 5198;
const base = `http://127.0.0.1:${PORT}`;
const server = spawn('npx', ['vite', '--mode', 'mock', '--port', String(PORT), '--strictPort', '--host', '127.0.0.1'], { cwd: root, stdio: 'ignore', detached: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 240; i++) {
  try { if ((await fetch(base)).ok) break; } catch { /* retry */ }
  await wait(250);
}

const pages = [
  ['dashboard', '/admin'], ['now-playing', '/admin/now-playing'], ['activity', '/admin/activity'], ['libraries', '/admin/libraries'],
  ['sources', '/admin/sources'], ['users', '/admin/users'], ['playback', '/admin/playback'], ['tasks', '/admin/tasks'],
  ['logs', '/admin/logs'], ['settings', '/admin/settings'], ['about', '/admin/about'],
];
const sizes = [['desktop', { width: 1440, height: 900 }, false], ['mobile', { width: 390, height: 844 }, true]];
const browser = await chromium.launch();
for (const [label, viewport, mobile] of sizes) {
  const ctx = await browser.newContext({ viewport, deviceScaleFactor: mobile ? 2 : 1, hasTouch: mobile, isMobile: mobile });
  await ctx.addInitScript(() => {
    localStorage.setItem('tachyon.token', 'mock-token');
    sessionStorage.setItem('tachyon.profilePicked', '1');
    localStorage.setItem('tachyon.user', JSON.stringify({ id: 'u1', name: 'joe', admin: true }));
    localStorage.setItem('tachyon.profiles', JSON.stringify([{ id: 'p1', name: 'Joe', color: '#7C9CFF' }]));
  });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => console.log('pageerror', label, e.message));
  page.on('console', (m) => m.type() === 'error' && console.log('console.error', label, m.text()));
  for (const [name, route] of pages) {
    await page.goto(base + route, { waitUntil: 'networkidle' });
    await wait(900);
    await page.screenshot({ path: path.join(out, `admin-${name}-${label}.png`) });
    console.log('shot', label, name);
  }
  // A modal and a confirm dialog on each size.
  await page.goto(base + '/admin/users', { waitUntil: 'networkidle' });
  await wait(500);
  await page.getByRole('button', { name: /new invite|create invite|invite/i }).first().click().catch(() => {});
  await wait(400);
  await page.screenshot({ path: path.join(out, `admin-modal-${label}.png`) });
  await ctx.close();
}
await browser.close();
try { process.kill(-server.pid); } catch { /* already gone */ }
