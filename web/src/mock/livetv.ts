/** Mock Live TV: 36 channels with four days of programmes (thousands of cells) and a few recordings. */
import type { Channel, Programme, Recording, RecordingState, Rule } from '../api/livetv';

const HOUR = 3600_000;
const MIN = 60_000;

const NAMES = ['10', '10 Bold', '10 Peach', '10 Shake', '9', '9Gem', '9Go!', '9Life', '9Rush', '7', '7two', '7mate', '7flix', 'ABC', 'ABC Kids', 'ABC Me', 'ABC News', 'SBS', 'SBS Viceland', 'SBS Food', 'NITV', 'Tunarr Sitcoms', 'Tunarr Movies', 'Tunarr Cartoons', 'Tunarr 80s', 'Tunarr Mystery', 'Tunarr Sci-Fi', 'Tunarr Docs', 'Tunarr Kids', 'Tunarr Music', 'Tunarr Crime', 'Tunarr Westerns', 'Tunarr Anime', 'Tunarr Sport', 'Tunarr Weather', 'Tunarr Classics'];
const SHOWS = ['Neighbours', 'The Chase', 'Home and Away', 'Seinfeld', 'Bluey', 'Gardening Australia', 'Evening News', 'MasterChef', 'Cricket: Test Match', 'Doctor Who', 'Columbo', 'Taskmaster', 'Planet Earth', 'Judge Judy', 'The Simpsons', 'Star Trek', 'Four Corners', 'Midsomer Murders', 'Grand Designs', 'QI'];
const SUBS = ['The Reckoning', 'Pilot', 'Second Thoughts', 'A Quiet Night', 'Homecoming', 'The Long Road', 'Off the Grid', 'Final Hour'];

function rng(seed: number) {
  let s = seed >>> 0 || 1;
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

export const CHANNELS: Channel[] = NAMES.map((name, i) => ({
  id: String(i + 1),
  tunerId: i < 22 ? '1' : '2',
  tunerName: i < 22 ? '10 Play' : 'Tunarr',
  number: String(i < 22 ? i + 1 : 100 + i - 21),
  name,
  logo: null,
  hd: i % 3 === 0,
  groupTitle: null,
  enabled: true,
  favourite: i === 0 || i === 13,
}));

const base = Math.floor(Date.now() / (30 * MIN)) * 30 * MIN - 6 * HOUR;
const PROGRAMMES: Programme[] = [];
const byChannel = new Map<string, Programme[]>();
let pid = 1;
for (const c of CHANNELS) {
  const r = rng(Number(c.id) * 7919);
  let t = base - Math.floor(r() * 3) * 30 * MIN;
  const list: Programme[] = [];
  while (t < base + 96 * HOUR) {
    const len = [30, 30, 60, 60, 90, 120][Math.floor(r() * 6)] * MIN;
    const title = SHOWS[Math.floor(r() * SHOWS.length)];
    const ep = 1 + Math.floor(r() * 20);
    list.push({
      id: String(pid++),
      channelId: c.id,
      start: new Date(t).toISOString(),
      stop: new Date(t + len).toISOString(),
      title,
      subtitle: SUBS[Math.floor(r() * SUBS.length)],
      description: `${title}: an episode full of ${SUBS[Math.floor(r() * SUBS.length)].toLowerCase()}. Mock guide data for ${c.name}.`,
      episodeNum: `S0${1 + Math.floor(r() * 4)}E${String(ep).padStart(2, '0')}`,
      categories: [['Drama', 'Comedy', 'News', 'Sport', 'Kids'][Math.floor(r() * 5)]],
      icon: null,
      isNew: r() < 0.3,
      isPremiere: r() < 0.03,
      recordingId: null,
      recordingState: null,
    });
    t += len;
  }
  byChannel.set(c.id, list);
  PROGRAMMES.push(...list);
}

let recId = 1;
const RECORDINGS: Recording[] = [];
const RULES: Rule[] = [{ id: '1', kind: 'series', title: 'Bluey', keyword: null, channelId: null, newOnly: false, padBeforeSecs: 60, padAfterSecs: 180, keepLast: 5, enabled: true }];

function addRecording(p: Programme, state: RecordingState = 'scheduled', detail: string | null = null): Recording {
  const ch = CHANNELS.find((c) => c.id === p.channelId)!;
  const r: Recording = {
    id: String(recId++), ruleId: null, channelId: p.channelId, programmeId: p.id, channelName: ch.name, title: p.title, subtitle: p.subtitle, description: p.description,
    episodeNum: p.episodeNum, icon: null, isNew: p.isNew, start: p.start, stop: p.stop, padBeforeSecs: 60, padAfterSecs: 180, state, detail,
    filePath: state === 'recorded' ? `${p.title}/${p.title} - ${p.episodeNum}.mkv` : null, sizeBytes: state === 'recorded' ? 1_400_000_000 : null, titleId: null,
  };
  RECORDINGS.push(r);
  p.recordingId = r.id;
  p.recordingState = state;
  return r;
}
{
  const upcoming = PROGRAMMES.filter((p) => Date.parse(p.start) > Date.now() + HOUR);
  addRecording(upcoming[10]);
  addRecording(upcoming[200], 'conflict', 'Tunarr has no free tuner slot (4): also recording Taskmaster (Tunarr Sitcoms)');
  const past = PROGRAMMES.filter((p) => Date.parse(p.stop) < Date.now() - HOUR);
  addRecording(past[5], 'recorded');
  addRecording(past[90], 'recorded');
}

const json = (body: unknown, status = 200) => ({ status, body });

export function handleLiveTv(method: string, path: string, q: URLSearchParams, body: unknown): { status: number; body?: unknown } | null {
  let m: RegExpExecArray | null;
  if (!path.startsWith('/livetv')) return null;
  const now = Date.now();
  const nowNext = (id: string) => {
    const l = byChannel.get(id) ?? [];
    const i = l.findIndex((p) => Date.parse(p.start) <= now && Date.parse(p.stop) > now);
    return { now: l[i] ?? null, next: l[i + 1] ?? null };
  };
  if (method === 'GET' && path === '/livetv/status') {
    return json({ enabled: true, canPlay: true, canRecord: true, tuners: [{ id: '1', name: '10 Play', tunerCount: 2, inUse: 0, recordings: 0, enabled: true, channels: 22 }, { id: '2', name: 'Tunarr', tunerCount: 4, inUse: 0, recordings: 0, enabled: true, channels: 14 }] });
  }
  if (method === 'GET' && path === '/livetv/channels') {
    const withNN = q.get('nowNext') === 'true';
    return json({ items: CHANNELS.map((c) => (withNN ? { ...c, ...nowNext(c.id) } : c)) });
  }
  if (method === 'GET' && (m = /^\/livetv\/guide$/.exec(path)) && m) {
    const start = Date.parse(q.get('start') ?? '') || now - HOUR;
    const end = Date.parse(q.get('end') ?? '') || start + 6 * HOUR;
    const ids = (q.get('channelIds') ?? '').split(',').filter(Boolean);
    const chans = CHANNELS.filter((c) => !ids.length || ids.includes(c.id));
    return json({
      start: new Date(start).toISOString(),
      end: new Date(end).toISOString(),
      channels: chans.map((c) => ({ channelId: c.id, programmes: (byChannel.get(c.id) ?? []).filter((p) => Date.parse(p.start) < end && Date.parse(p.stop) > start) })),
    });
  }
  if (method === 'PUT' && (m = /^\/livetv\/channels\/([^/]+)\/favourite$/.exec(path))) {
    const c = CHANNELS.find((x) => x.id === m![1]);
    if (!c) return json({ error: { code: 'not_found', message: 'no such channel' } }, 404);
    c.favourite = true;
    return json(c);
  }
  if (method === 'DELETE' && (m = /^\/livetv\/channels\/([^/]+)\/favourite$/.exec(path))) {
    const c = CHANNELS.find((x) => x.id === m![1]);
    if (!c) return json({ error: { code: 'not_found', message: 'no such channel' } }, 404);
    c.favourite = false;
    return json(c);
  }
  if (method === 'POST' && (m = /^\/livetv\/channels\/([^/]+)\/play$/.exec(path))) {
    const c = CHANNELS.find((x) => x.id === m![1]);
    if (!c) return json({ error: { code: 'not_found', message: 'no such channel' } }, 404);
    return json({ id: `live-${c.id}`, live: true, channel: c, ...nowNext(c.id), url: 'mock:live', hlsUrl: 'mock:live', mime: 'application/vnd.apple.mpegurl', method: 'remux', reasons: [] });
  }
  if (method === 'POST' && /^\/livetv\/sessions\/[^/]+\/stop$/.test(path)) return { status: 204 };
  if (method === 'GET' && path === '/livetv/recordings') return json({ items: RECORDINGS });
  if (method === 'POST' && path === '/livetv/recordings') {
    const p = PROGRAMMES.find((x) => x.id === (body as { programmeId?: string })?.programmeId);
    if (!p) return json({ error: { code: 'not_found', message: 'no such programme' } }, 404);
    return json(addRecording(p), 201);
  }
  if (method === 'DELETE' && (m = /^\/livetv\/recordings\/([^/]+)$/.exec(path))) {
    const i = RECORDINGS.findIndex((r) => r.id === m![1]);
    if (i < 0) return json({ error: { code: 'not_found', message: 'no such recording' } }, 404);
    const [r] = RECORDINGS.splice(i, 1);
    const p = PROGRAMMES.find((x) => x.id === r.programmeId);
    if (p) {
      p.recordingId = null;
      p.recordingState = null;
    }
    return { status: 204 };
  }
  if (method === 'GET' && path === '/livetv/rules') return json({ items: RULES });
  if (method === 'POST' && path === '/livetv/rules') {
    const b = (body ?? {}) as Partial<Rule> & { programmeId?: string };
    const p = b.programmeId ? PROGRAMMES.find((x) => x.id === b.programmeId) : undefined;
    const kind = b.kind ?? (b.keyword ? 'keyword' : 'series');
    const r: Rule = { id: String(RULES.length + 10), kind, title: kind === 'series' ? (b.title ?? p?.title ?? null) : null, keyword: kind === 'keyword' ? (b.keyword ?? null) : null, channelId: null, newOnly: !!b.newOnly, padBeforeSecs: 60, padAfterSecs: 180, keepLast: null, enabled: true };
    RULES.push(r);
    return json(r, 201);
  }
  if (method === 'PATCH' && (m = /^\/livetv\/rules\/([^/]+)$/.exec(path))) {
    const r = RULES.find((x) => x.id === m![1]);
    if (!r) return json({ error: { code: 'not_found', message: 'no such rule' } }, 404);
    Object.assign(r, body);
    return json(r);
  }
  if (method === 'DELETE' && (m = /^\/livetv\/rules\/([^/]+)$/.exec(path))) {
    const i = RULES.findIndex((x) => x.id === m![1]);
    if (i >= 0) RULES.splice(i, 1);
    return { status: 204 };
  }
  return json({ error: { code: 'not_found', message: `No mock route for ${method} ${path}` } }, 404);
}

export const MOCK_PROGRAMME_COUNT = PROGRAMMES.length;

// ---- admin (mock) ----
const ADMIN_TUNERS = [
  { id: '1', name: '10 Play', kind: 'hdhomerun', url: 'http://192.168.1.124:5005', xmltvUrl: null, tunerCount: 4, enabled: true, origin: 'config', lastRefreshAt: new Date(Date.now() - 600_000).toISOString(), lastError: null, channelCount: 22, programmeCount: 1480, inUse: 1, liveViewers: 1, recordings: 0 },
  { id: '2', name: 'Tunarr', kind: 'hdhomerun', url: 'http://192.168.1.124:8000', xmltvUrl: 'http://192.168.1.124:8000/api/xmltv.xml', tunerCount: 2, enabled: true, origin: 'admin', lastRefreshAt: new Date(Date.now() - 3_600_000).toISOString(), lastError: null, channelCount: CHANNELS.length - 22, programmeCount: 4660, inUse: 0, liveViewers: 0, recordings: 0 },
  { id: '3', name: '9Now', kind: 'hdhomerun', url: 'http://192.168.1.124:5006', xmltvUrl: null, tunerCount: 2, enabled: true, origin: 'config', lastRefreshAt: null, lastError: 'lineup.json answered 500 Internal Server Error', channelCount: 0, programmeCount: 0, inUse: 0, liveViewers: 0, recordings: 0 },
];
export function handleLiveTvAdmin(method: string, path: string, body: unknown): { status: number; body?: unknown } | null {
  if (!path.startsWith('/admin/livetv')) return null;
  if (method === 'GET' && path === '/admin/livetv/tuners') return { status: 200, body: { items: ADMIN_TUNERS, recordingsDir: '/recordings' } };
  if (method === 'GET' && path === '/admin/livetv/channels') return { status: 200, body: { items: CHANNELS } };
  if (method === 'GET' && path === '/admin/livetv/sessions') return { status: 200, body: { items: [{ channelId: '1', tunerId: '1', viewers: 1, method: 'remux', startedSecsAgo: 754 }] } };
  if (method === 'POST' && path.endsWith('/refresh')) return { status: 202, body: { started: true } };
  if (method === 'POST' && path === '/admin/livetv/tuners') {
    const b = body as Record<string, unknown>;
    const t = { ...ADMIN_TUNERS[1], ...b, id: String(ADMIN_TUNERS.length + 1), origin: 'admin', channelCount: 0, programmeCount: 0, lastRefreshAt: null } as (typeof ADMIN_TUNERS)[number];
    ADMIN_TUNERS.push(t);
    return { status: 201, body: t };
  }
  let m = /^\/admin\/livetv\/tuners\/([^/]+)$/.exec(path);
  if (m) {
    const i = ADMIN_TUNERS.findIndex((t) => t.id === m![1]);
    if (i < 0) return { status: 404, body: { error: { code: 'not_found', message: 'no such tuner' } } };
    if (method === 'PATCH') { Object.assign(ADMIN_TUNERS[i], body as object); return { status: 200, body: ADMIN_TUNERS[i] }; }
    if (method === 'DELETE') { ADMIN_TUNERS.splice(i, 1); return { status: 204 }; }
  }
  m = /^\/admin\/livetv\/channels\/([^/]+)$/.exec(path);
  if (m && method === 'PATCH') {
    const c = CHANNELS.find((x) => x.id === m![1]);
    if (!c) return { status: 404 };
    c.enabled = !!(body as { enabled?: boolean }).enabled;
    return { status: 200, body: c };
  }
  return null;
}
