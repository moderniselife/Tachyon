// Usage: npm run shots   (starts the mock dev server, captures screenshots into web/screenshots/)
import { chromium } from 'playwright';
import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.join(root, 'screenshots');
mkdirSync(out, { recursive: true });
const PORT = 5199;
const base = `http://127.0.0.1:${PORT}`;
const media = process.env.SHOT_MEDIA ? `&media=${encodeURIComponent(process.env.SHOT_MEDIA)}` : '';

const server = spawn('npx', ['vite', '--mode', 'mock', '--port', String(PORT), '--strictPort', '--host', '127.0.0.1'], { cwd: root, stdio: 'ignore', detached: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 60; i++) {
  try { if ((await fetch(base)).ok) break; } catch { /* retry */ }
  await wait(250);
}

const browser = await chromium.launch();
const profiles = [
  { name: 'desktop', viewport: { width: 1440, height: 900 }, query: '' },
  { name: 'mobile', viewport: { width: 390, height: 844 }, query: '', mobile: true },
  { name: 'tv', viewport: { width: 1920, height: 1080 }, query: 'tv=1' },
];
const pages = [
  ['home', '/'],
  ['new', '/new'],
  ['mine', '/mine'],
  ['downloads', '/downloads'],
  ['library', '/library/anime'],
  ['title', '/title/the-office'],
  ['player', '/play/the-office-s2e5'],
  ['search', '/search?q=o'],
];

for (const p of profiles) {
  const ctx = await browser.newContext({ viewport: p.viewport, deviceScaleFactor: p.mobile ? 2 : 1, hasTouch: !!p.mobile, isMobile: !!p.mobile });
  await ctx.addInitScript(() => {
    localStorage.setItem('tachyon.token', 'mock-token');
    localStorage.setItem('tachyon.user', JSON.stringify({ id: 'u1', name: 'demo' }));
    sessionStorage.setItem('tachyon.profilePicked', '1');
    localStorage.setItem('tachyon.profiles', JSON.stringify([{ id: 'p1', name: 'Joe', color: '#7C9CFF' }]));
  });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => console.log('pageerror', p.name, e.message));
  page.on('console', (m) => m.type() === 'error' && console.log('console.error', p.name, m.text()));
  for (const [name, route] of pages) {
    const sep = route.includes('?') ? '&' : '?';
    const q = [p.query, route.startsWith('/play') ? media.slice(1) : ''].filter(Boolean).join('&');
    await page.goto(`${base}${route}${q ? sep + q : ''}`, { waitUntil: 'networkidle' });
    await wait(route.startsWith('/play') ? 1800 : 700);
    if (p.name === 'tv' && name === 'home') await page.waitForSelector('.hero-play', { timeout: 8000 }).catch(() => console.log('no hero-play on tv home'));
    if (name === 'player') await page.mouse.move(300, 300);
    await page.screenshot({ path: path.join(out, `${p.name}-${name}.png`) });
    console.log('shot', p.name, name);
  }
  await ctx.close();
}
await browser.close();
try { process.kill(-server.pid); } catch { /* already gone */ }
