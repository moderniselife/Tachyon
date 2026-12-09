import type { AdminChannel, GuideEntry, ImportReport, LineupSuggestion, ReportItem, ScheduleDay } from '../admin/channels';

type Reply = { status: number; body?: unknown };
const ok = (body: unknown, status = 200): Reply => ({ status, body });
const err = (status: number, message: string): Reply => ({ status, body: { error: { code: status === 404 ? 'not_found' : 'bad_request', message } } });

const tpl = { pools: { sit: { kinds: ['sitcom'] }, kids: { kinds: ['kids'] } }, fallback: 'sit', daily: [{ at: '05:00', pool: 'kids', block: [1, 3] }, { at: '19:30', pool: 'sit', tentpole: true }] };

const CHANNELS: AdminChannel[] = [
  { id: 1, number: 701, name: 'Laugh Track', logo: null, groupTitle: 'Syndicate', kind: 'manual', template: {}, config: { lineup: [], keepTimes: true }, brief: null, classification: 'none', enabled: true, active: true, fillerListIds: [], allowFriendServers: false, origin: 'tunarr' },
  { id: 2, number: 720, name: 'Comedy Vault', logo: null, groupTitle: 'Syndicate', kind: 'syndicate-template', template: tpl, config: {}, brief: null, classification: 'fta', enabled: true, active: true, fillerListIds: [], allowFriendServers: false, origin: 'syndicate' },
  { id: 3, number: 770, name: 'Frasier', logo: null, groupTitle: 'Syndicate', kind: 'single-show', template: {}, config: { show: 'Frasier' }, brief: null, classification: 'none', enabled: true, active: true, fillerListIds: [], allowFriendServers: false, origin: 'admin' },
  { id: 4, number: 800, name: 'Sunday movies', logo: null, groupTitle: null, kind: 'ai', template: tpl, config: {}, brief: 'Classic films for a Sunday afternoon', classification: 'subscription', enabled: false, active: false, fillerListIds: [], allowFriendServers: true, origin: 'ai' },
];
let nextId = 5;

const SHOWS = ['Frasier', 'Cheers', 'Friends', 'Futurama', 'The Big Bang Theory', 'King of the Hill', 'Bluey'];
function day(date: string, seed: number, provisional: boolean): ScheduleDay {
  const items: GuideEntry[] = [];
  let t = new Date(`${date}T06:00:00`).getTime();
  const end = t + 24 * 3_600_000;
  let i = seed;
  while (t < end) {
    const flex = i % 9 === 4;
    const mins = flex ? 5 : [22, 22, 30, 44, 22][i % 5];
    const s = SHOWS[i % SHOWS.length];
    items.push({ kind: flex ? 'gap' : 'content', startsAt: new Date(t).toISOString(), endsAt: new Date(t + mins * 60_000).toISOString(), titleId: flex ? null : 100 + i, title: flex ? '' : s, label: flex ? 'flex' : `S0${(i % 4) + 1}E${String((i % 20) + 1).padStart(2, '0')} Episode`, slot: null, provisional, remote: null });
    t += mins * 60_000;
    i += 1;
  }
  return { day: date, provisional, preview: provisional, items };
}

function nowPlaying(c: AdminChannel) {
  if (!c.active) return null;
  const d = new Date();
  const t = Math.floor(d.getTime() / (22 * 60_000)) * 22 * 60_000;
  return { title: SHOWS[(c.id + Math.floor(t / 1_320_000)) % SHOWS.length], label: 'S02E07 Mock episode', startsAt: new Date(t).toISOString(), endsAt: new Date(t + 22 * 60_000).toISOString() };
}

const RUN_ITEMS = (status: string, n: number, extra: Partial<ReportItem> = {}): ReportItem[] =>
  Array.from({ length: n }, (_, i) => ({ status, channel: 701 + (i % 3), channelName: ['Laugh Track', 'Case File', 'The Shed'][i % 3], show: SHOWS[i % SHOWS.length], season: 1 + (i % 3), episode: 1 + i, title: `Episode ${i + 1}`, ...extra }));

let tunarrReport: ImportReport | null = null;

const SUGGESTIONS: LineupSuggestion[] = [
  { number: 800, name: 'Sitcom central', brief: 'Sitcoms all day, kids shows at breakfast', classification: 'subscription', template: tpl, notes: ['Uses 12 shows from your library.'] },
  { number: 801, name: 'Saturday cartoons', brief: 'Animation for the weekend', classification: 'kids', template: tpl, notes: [] },
  { number: 802, name: 'Late night animation', brief: 'Adult animation after 21:00', classification: 'fta', template: tpl, notes: ['Held back until 21:00 by the free-to-air rules.'] },
];

export function handleChannelsAdmin(method: string, path: string, q: URLSearchParams, body: unknown): Reply | null {
  if (!path.startsWith('/admin/channels')) return null;
  const b = (body ?? {}) as Record<string, unknown>;
  if (method === 'GET' && path === '/admin/channels') return ok({ items: CHANNELS.map((c) => ({ ...c, nowPlaying: nowPlaying(c) })) });
  if (method === 'POST' && path === '/admin/channels') {
    if (CHANNELS.some((c) => c.number === b.number)) return err(409, 'a channel with this number already exists');
    const c = { id: nextId++, logo: null, groupTitle: null, template: {}, config: {}, brief: null, classification: 'subscription', enabled: true, active: true, fillerListIds: [], allowFriendServers: false, origin: 'admin', kind: 'syndicate-template', ...b } as unknown as AdminChannel;
    CHANNELS.push(c);
    return ok(c, 201);
  }
  if (method === 'GET' && path === '/admin/channels/filler-lists') return ok({ items: [{ id: 1, name: 'Bumpers', items: 14 }, { id: 2, name: 'Station idents', items: 6 }] });
  if (method === 'POST' && path === '/admin/channels/replan') return ok({ channelsPlanned: CHANNELS.filter((c) => c.enabled).length, channelsSkipped: [], daysPlanned: 21, provisional: false, libraryEmpty: false });
  if (method === 'POST' && path === '/admin/channels/import/tunarr') {
    const input = b as { baseUrl?: string };
    if (input.baseUrl?.includes('bad')) return err(400, 'GET /api/channels: error sending request (connection refused)');
    const matched = RUN_ITEMS('matched', 24, { by: 'ShowIds' });
    const friend = RUN_ITEMS('friend_server', 3, { server: "Bob's Plex" });
    const unmatched = [...RUN_ITEMS('unmatched', 9, { server: 'Home Plex', note: 'not in your library' }), { status: 'unmatched', channel: 702, channelName: 'Case File', title: '', note: 'redirect to channel 2' }];
    tunarrReport = { id: 7, source: 'tunarr', startedAt: new Date().toISOString(), finishedAt: new Date().toISOString(), ok: true, summary: { programmes: 37, flex: 4, counts: { matched: 24, friend_server: 3, unmatched: 10 } }, matched, friendServer: friend, unmatched, warnings: [], channels: [] };
    return ok({ runId: 7, channels: 3, created: 1, updated: 2, skipped: 0, programmes: 37, matched: 24, friendServer: 3, unmatched: 10, flex: 4, fillerLists: 0 });
  }
  if (method === 'POST' && path === '/admin/channels/import/syndicate') {
    const text = typeof body === 'string' ? body : '';
    if (!/\[\[?channel/i.test(text)) return err(400, 'channels.toml: no [[channel]] tables found');
    return ok({ runId: 8, created: 2, updated: 1, skipped: 0, warnings: ['channel 710: pool "late" has no shows in your library'] });
  }
  if (method === 'GET' && path === '/admin/channels/import/report') {
    const src = q.get('source');
    if (src === 'tunarr' && tunarrReport) return ok(tunarrReport);
    return err(404, 'no import has run yet');
  }
  if (method === 'POST' && path === '/admin/channels/ai/channel') {
    if (!String(b.brief ?? '').trim()) return err(400, 'write a brief first');
    return ok({ name: 'Sunday movies', classification: b.classification ?? 'subscription', template: tpl, notes: ['Added a fallback pool so no slot runs empty.'], preview: day(new Date().toISOString().slice(0, 10), 3, true).items });
  }
  if (method === 'POST' && path === '/admin/channels/ai/lineup') return ok({ items: SUGGESTIONS.slice(0, Math.max(1, Math.min(3, Number(b.count) || 3))) });
  const m = /^\/admin\/channels\/(\d+)(\/schedule|\/replan)?$/.exec(path);
  if (!m) return null;
  const c = CHANNELS.find((x) => x.id === Number(m[1]));
  if (!c) return err(404, 'no such channel');
  if (m[2] === '/schedule' && method === 'GET') {
    const from = q.get('from') ?? new Date().toISOString().slice(0, 10);
    const days = Math.min(14, Number(q.get('days')) || 3);
    const out = Array.from({ length: days }, (_, i) => {
      const d = new Date(`${from}T00:00:00Z`);
      d.setUTCDate(d.getUTCDate() + i);
      const iso = d.toISOString().slice(0, 10);
      return day(iso, c.id + i, i > 1);
    });
    return ok({ channelId: c.id, number: c.number, name: c.name, days: out });
  }
  if (m[2] === '/replan' && method === 'POST') return ok({ channelsPlanned: 1, channelsSkipped: [], daysPlanned: 14, provisional: false, libraryEmpty: false });
  if (m[2]) return null;
  if (method === 'GET') return ok({ ...c, nowPlaying: nowPlaying(c) });
  if (method === 'PATCH' || method === 'PUT') {
    if (typeof b.number === 'number' && CHANNELS.some((x) => x.id !== c.id && x.number === b.number)) return err(409, 'a channel with this number already exists');
    Object.assign(c, b);
    return ok(c);
  }
  if (method === 'DELETE') {
    CHANNELS.splice(CHANNELS.indexOf(c), 1);
    return { status: 204 };
  }
  return null;
}
