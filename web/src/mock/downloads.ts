// Mock offline downloads: jobs that take a few seconds to "prepare", then are ready.
import * as db from './data';
import type { Download, DownloadQuality, AdminDownloads } from '../api/downloads';
import { QUALITIES, estimateBytes } from '../api/downloads';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const empty = () => new Response(null, { status: 204 });

interface Job {
  id: string;
  titleId: string;
  requested: DownloadQuality;
  quality: DownloadQuality;
  createdAt: number;
  /** ms until ready; 0 = at once. */
  takes: number;
}

let jobs: Job[] = [];
let next = 1;
const BUDGET = 50_000_000_000;

function describe(titleId: string): { kind: 'movie' | 'episode'; title: string; subtitle: string | null; art: Download['art']; year: number | null; durationMs: number } | null {
  const ep = db.parseEp(titleId);
  if (ep) {
    const def = ep.def;
    return { kind: 'episode', title: def.title, subtitle: `S${String(ep.s).padStart(2, '0')}E${String(ep.e).padStart(2, '0')} · Episode ${ep.e}`, art: db.card(def).art, year: def.year, durationMs: def.epMin * 60000 };
  }
  const def = db.find(titleId);
  if (!def || def.kind !== 'movie') return null;
  return { kind: 'movie', title: def.title, subtitle: null, art: db.card(def).art, year: def.year, durationMs: (def.runtimeMin ?? 100) * 60000 };
}

function view(j: Job, now = Date.now()): Download | null {
  const d = describe(j.titleId);
  if (!d) return null;
  const done = now - j.createdAt >= j.takes;
  const progress = done ? 1 : Math.min(0.99, (now - j.createdAt) / j.takes);
  const state = done ? 'ready' : progress < 0.05 ? 'queued' : 'preparing';
  const size = estimateBytes(j.quality, d.durationMs, 4_200_000_000);
  return {
    id: j.id,
    titleId: j.titleId,
    kind: d.kind,
    title: d.title,
    subtitle: d.subtitle,
    art: d.art,
    year: d.year,
    quality: j.quality,
    requestedQuality: j.requested,
    state,
    progress,
    sizeBytes: done ? size : null,
    estimatedBytes: size,
    durationMs: d.durationMs,
    fileUrl: done ? `/api/v1/downloads/${j.id}/file?token=mock-token` : null,
    subtitles: done ? [{ index: 2, language: 'eng', title: 'English', url: `/api/v1/downloads/${j.id}/subtitles/2.vtt?token=mock-token` }] : [],
    error: null,
    createdAt: new Date(j.createdAt).toISOString(),
    readyAt: done ? new Date(j.createdAt + j.takes).toISOString() : null,
    expiresAt: done && j.quality !== 'original' ? new Date(j.createdAt + j.takes + 7 * 86_400_000).toISOString() : null,
    reasons: j.requested !== j.quality ? ['this device cannot play the original file, so it is converted (high quality)'] : [],
  };
}

export function handleDownloads(method: string, path: string, body: unknown): Response | null {
  let m: RegExpExecArray | null;
  if (method === 'GET' && path === '/downloads') return json(jobs.map((j) => view(j)).filter(Boolean).reverse());
  if (method === 'POST' && (m = /^\/titles\/([^/]+)\/downloads$/.exec(path))) {
    const b = (body ?? {}) as { quality?: string; profile?: { containers?: string[] } };
    if (!b.quality || !(b.quality in QUALITIES)) return json({ error: { code: 'bad_request', message: 'unknown quality' } }, 400);
    if (!describe(m[1])) return json({ error: { code: 'not_found', message: 'no such title' } }, 404);
    const requested = b.quality as DownloadQuality;
    // like the server: a device that can't play the file as it is gets "high" instead of "original"
    const quality: DownloadQuality = requested === 'original' && !(b.profile?.containers ?? []).includes('mkv') ? 'high' : requested;
    const have = jobs.find((j) => j.titleId === m![1] && j.quality === quality);
    if (have) return json(view(have), 200);
    const job: Job = { id: String(next++), titleId: m[1], requested, quality, createdAt: Date.now(), takes: quality === 'original' ? 0 : 5000 };
    jobs.push(job);
    return json(view(job), 201);
  }
  if (method === 'DELETE' && (m = /^\/(?:admin\/)?downloads\/([^/]+)$/.exec(path))) {
    const had = jobs.length;
    jobs = jobs.filter((j) => j.id !== m![1]);
    return jobs.length < had ? empty() : json({ error: { code: 'not_found', message: 'no such download' } }, 404);
  }
  if (method === 'GET' && path === '/admin/downloads') {
    const items = jobs
      .map((j) => view(j))
      .filter((d): d is Download => !!d)
      .map((d) => ({ ...d, profileId: 'p1', profile: 'Joe', user: 'joe' }))
      .reverse();
    const out: AdminDownloads = { items, usedBytes: items.reduce((n, d) => n + (d.quality === 'original' ? 0 : d.sizeBytes ?? d.estimatedBytes ?? 0), 0), budgetBytes: BUDGET, transcodes: 1, running: items.filter((d) => d.state === 'preparing').length, paused: false };
    return json(out);
  }
  return null;
}
