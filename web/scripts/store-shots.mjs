// Usage: node scripts/store-shots.mjs [outDir]
// Screenshots for the App Store and the README: the mock server with the open-movie marketing set
// (Blender Foundation films, CC BY; see docs/site/marketing/CREDITS.md), at App Store sizes.
import { chromium } from 'playwright';
import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.resolve(process.argv[2] ?? path.join(root, 'screenshots', 'store'));
mkdirSync(out, { recursive: true });
const PORT = 5198;
const base = `http://127.0.0.1:${PORT}`;
const server = spawn('npx', ['vite', '--mode', 'mock', '--port', String(PORT), '--strictPort', '--host', '127.0.0.1'], {
  cwd: root, stdio: 'ignore', detached: true, env: { ...process.env, VITE_MOCKSET: 'marketing' },
});
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 80; i++) {
  try { if ((await fetch(base)).ok) break; } catch { /* retry */ }
  await wait(250);
}

const devices = [
  // iPhone 6.9" (1320x2868), iPad 13" (2064x2752), Apple TV (3840x2160), README (2880x1800)
  { name: 'phone', viewport: { width: 440, height: 956 }, scale: 3, mobile: true, safe: [59, 34], pages: [['home', '/'], ['title', '/title/sintel'], ['live', '/live'], ['search', '/search?q=s']] },
  { name: 'pad', viewport: { width: 1032, height: 1376 }, scale: 2, mobile: true, safe: [24, 20], pages: [['home', '/'], ['title', '/title/spring']] },
  { name: 'tv', viewport: { width: 1920, height: 1080 }, scale: 2, query: 'tv=1', pages: [['home', '/'], ['title', '/title/cosmos-laundromat']] },
  { name: 'desktop', viewport: { width: 1440, height: 900 }, scale: 2, pages: [['home', '/'], ['title', '/title/tears-of-steel'], ['live', '/live']] },
];

const browser = await chromium.launch();
for (const d of devices) {
  const ctx = await browser.newContext({ viewport: d.viewport, deviceScaleFactor: d.scale, hasTouch: !!d.mobile, isMobile: !!d.mobile });
  await ctx.addInitScript(() => {
    localStorage.setItem('tachyon.token', 'mock-token');
    localStorage.setItem('tachyon.user', JSON.stringify({ id: 'u1', name: 'demo' }));
    localStorage.setItem('tachyon.profiles', JSON.stringify([{ id: 'p1', name: 'Joe', color: '#7C9CFF' }]));
  });
  // Stand in for the status bar and home indicator, so the header and tab bar sit where they do on a device.
  if (d.safe) await ctx.addInitScript((css) => {
    document.addEventListener('DOMContentLoaded', () => { const s = document.createElement('style'); s.textContent = css; document.head.append(s); });
  }, `:root { --safe-top: ${d.safe[0]}px; --safe-bottom: ${d.safe[1]}px; }`);
  const page = await ctx.newPage();
  page.on('pageerror', (e) => console.log('pageerror', d.name, e.message));
  for (const [name, route] of d.pages) {
    const q = ['mockset=marketing', d.query].filter(Boolean).join('&');
    await page.goto(`${base}${route}${route.includes('?') ? '&' : '?'}${q}`, { waitUntil: 'networkidle' });
    await wait(800);
    // Lazy artwork: scroll the page through once, then wait for every picture.
    await page.evaluate(async () => {
      for (const el of document.querySelectorAll('img')) el.loading = 'eager';
      const h = document.documentElement.scrollHeight;
      for (let y = 0; y < h; y += 600) { window.scrollTo(0, y); await new Promise((r) => setTimeout(r, 60)); }
      window.scrollTo(0, 0);
      await Promise.all([...document.images].map((i) => (i.complete ? null : new Promise((r) => { i.onload = i.onerror = r; }))));
    });
    await wait(1200);
    await page.screenshot({ path: path.join(out, `${d.name}-${name}.png`) });
    console.log('shot', d.name, name);
  }
  await ctx.close();
}
await browser.close();
try { process.kill(-server.pid); } catch { /* already gone */ }
