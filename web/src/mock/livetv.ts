/** Mock Live TV: 36 channels with four days of programmes (thousands of cells) and a few recordings. */
import type { Channel, Programme, Recording, RecordingState, Rule } from '../api/livetv';
import { MARKETING, FILMS, artUrls } from './marketing';

const HOUR = 3600_000;
const MIN = 60_000;

// Marketing set: made-up networks and channels, with the open movies airing among made-up programmes.
const MKT_NAMES = ['Beacon', 'Beacon 2', 'Beacon Kids', 'Beacon Cine', 'Kestrel One', 'Kestrel Two', 'Kestrel Docs', 'Kestrel Sport', 'Meridian', 'Meridian 2', 'Meridian Life', 'Meridian News', 'Harbour', 'Harbour Gold', 'Harbour Kids', 'Open Movies', 'Short Films', 'Animation Station', 'Late Cinema'];
const MKT_OWN = 15; // channels from this index on are scheduled channels (the second "tuner")
interface MktShow { title: string; cat: string; blurb: string; art?: string }
const MKT_SHOWS: MktShow[] = [
  { title: 'Evening Bulletin', cat: 'News', blurb: 'The day\u2019s news, weather and sport.' },
  { title: 'Morning Light', cat: 'Lifestyle', blurb: 'Breakfast television with news, recipes and a walk through the garden.', art: 'spring' },
  { title: 'The Weekend Quiz', cat: 'Entertainment', blurb: 'Two teams, one buzzer and a great many trick questions.' },
  { title: 'Harbour Lights', cat: 'Drama', blurb: 'Life in a fishing town that is quieter than it looks.', art: 'cosmos-laundromat' },
  { title: 'Match of the Week', cat: 'Sport', blurb: 'Highlights and talking points from the weekend\u2019s games.' },
  { title: 'Wild Coastlines', cat: 'Documentary', blurb: 'A season on a stretch of coast, told through the animals that live there.', art: 'spring' },
  { title: 'Kitchen Table', cat: 'Lifestyle', blurb: 'Home cooks, one recipe each, and a very long table.' },
  { title: 'The Late Review', cat: 'Talk', blurb: 'Critics argue about the week\u2019s films, books and television.' },
  { title: 'Tiny Explorers', cat: 'Kids', blurb: 'Small adventures for small people, with a llama.', art: 'caminandes-llamigos' },
  { title: 'Cartoon Corner', cat: 'Kids', blurb: 'A mixed bag of animated shorts.', art: 'big-buck-bunny' },
  { title: 'Inspector Hale', cat: 'Drama', blurb: 'A tired detective, a small town and a case that will not stay closed.', art: 'elephants-dream' },
  { title: 'Night Owls', cat: 'Comedy', blurb: 'Sketches and stand-up for people who are still awake.', art: 'sprite-fright' },
];
const MKT_FILM_SHOWS: MktShow[] = FILMS.map((f) => ({ title: f.title, cat: 'Movie', blurb: f.overview, art: f.slug }));
const MKT_BY = (titles: string[]) => MKT_SHOWS.filter((x) => titles.includes(x.title));
function mktPool(name: string): MktShow[] {
  if (/Cine|Films|Movies|Short/.test(name)) return MKT_FILM_SHOWS;
  if (name === 'Animation Station') return MKT_FILM_SHOWS.filter((x) => /Animation/.test(FILMS.find((f) => f.title === x.title)!.genres.join()));
  if (/Kids/.test(name)) return MKT_BY(['Tiny Explorers', 'Cartoon Corner']);
  if (/Docs/.test(name)) return MKT_BY(['Wild Coastlines', 'Kitchen Table']);
  if (/News/.test(name)) return MKT_BY(['Evening Bulletin', 'The Late Review']);
  if (/Sport/.test(name)) return MKT_BY(['Match of the Week', 'Evening Bulletin']);
  return [...MKT_SHOWS.filter((x) => x.cat !== 'Kids'), ...MKT_FILM_SHOWS.slice(0, 3)];
}

const NAMES = MARKETING ? MKT_NAMES : ['10', '10 Bold', '10 Peach', '10 Shake', '9', '9Gem', '9Go!', '9Life', '9Rush', '7', '7two', '7mate', '7flix', 'ABC', 'ABC Kids', 'ABC Me', 'ABC News', 'SBS', 'SBS Viceland', 'SBS Food', 'NITV', 'Tunarr Sitcoms', 'Tunarr Movies', 'Tunarr Cartoons', 'Tunarr 80s', 'Tunarr Mystery', 'Tunarr Sci-Fi', 'Tunarr Docs', 'Tunarr Kids', 'Tunarr Music', 'Tunarr Crime', 'Tunarr Westerns', 'Tunarr Anime', 'Tunarr Sport', 'Tunarr Weather', 'Tunarr Classics'];
const SHOWS = ['Neighbours', 'The Chase', 'Home and Away', 'Seinfeld', 'Bluey', 'Gardening Australia', 'Evening News', 'MasterChef', 'Cricket: Test Match', 'Doctor Who', 'Columbo', 'Taskmaster', 'Planet Earth', 'Judge Judy', 'The Simpsons', 'Star Trek', 'Four Corners', 'Midsomer Murders', 'Grand Designs', 'QI'];
const SUBS = ['The Reckoning', 'Pilot', 'Second Thoughts', 'A Quiet Night', 'Homecoming', 'The Long Road', 'Off the Grid', 'Final Hour'];

function rng(seed: number) {
  let s = seed >>> 0 || 1;
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

/** The mock's stand-in for the server's network rules. */
function networkOf(name: string, tunarr: boolean): { id: string; name: string; colour: string | null } {
  if (MARKETING) {
    if (tunarr) return { id: 'your-channels', name: 'Your channels', colour: null };
    if (/^Beacon/.test(name)) return { id: 'beacon', name: 'Beacon', colour: '#e5533d' };
    if (/^Kestrel/.test(name)) return { id: 'kestrel', name: 'Kestrel', colour: '#3b82f6' };
    if (/^Meridian/.test(name)) return { id: 'meridian', name: 'Meridian', colour: '#e0a526' };
    return { id: 'harbour', name: 'Harbour', colour: '#14b8a6' };
  }
  if (tunarr) return { id: 'your-channels', name: 'Your channels', colour: null };
  if (/^7/.test(name)) return { id: 'seven', name: 'Seven', colour: '#d80018' };
  if (/^9/.test(name)) return { id: 'nine', name: 'Nine', colour: '#3090d8' };
  if (/^10/.test(name)) return { id: 'ten', name: '10', colour: '#2a5cff' };
  if (/^ABC/.test(name)) return { id: 'abc', name: 'ABC', colour: '#18a8d8' };
  return { id: 'sbs', name: 'SBS', colour: '#e8b000' };
}

/** A channel logo as an inline picture: the name in white, so the mock needs no image files. */
const MKT_MARKS: Record<string, string> = { Beacon: 'B', 'Beacon 2': 'B2', 'Beacon Kids': 'B Kids', 'Beacon Cine': 'B Films', 'Kestrel One': 'K1', 'Kestrel Two': 'K2', 'Kestrel Docs': 'K Docs', 'Kestrel Sport': 'K Sport', Meridian: 'M', 'Meridian 2': 'M2', 'Meridian Life': 'M Life', 'Meridian News': 'M News', Harbour: 'H', 'Harbour Gold': 'H Gold', 'Harbour Kids': 'H Kids', 'Open Movies': 'Open', 'Short Films': 'Shorts', 'Animation Station': 'Anim', 'Late Cinema': 'Late' };
const logoOf = (name: string, mark = false) => {
  const text = MARKETING && mark ? MKT_MARKS[name] ?? name : name;
  const size = MARKETING ? Math.max(20, Math.min(52, Math.round(138 / (0.78 * text.length)))) : name.length > 7 ? 26 : 44;
  return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="160" height="90" viewBox="0 0 160 90"><text x="80" y="${MARKETING ? 45 + Math.round(size * 0.36) : 58}" font-family="Arial Black, Arial, sans-serif" font-weight="900" font-size="${size}" fill="#fff" text-anchor="middle">${text.replace(/&/g, '&amp;')}</text></svg>`)}`;
};

/** Programme art for a few shows: a gradient with the title, enough to exercise the billboard. */
const ART: Record<string, string> = { 'Cricket: Test Match': 'Sport', 'Planet Earth': 'Documentary', 'Star Trek': 'Movie', Columbo: 'Movie', 'Doctor Who': 'Drama', 'Grand Designs': 'Lifestyle' };
function artOf(title: string): string {
  let h = 0;
  for (const ch of title) h = (h * 31 + ch.charCodeAt(0)) % 360;
  return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720" viewBox="0 0 1280 720"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="hsl(${h},60%,38%)"/><stop offset="1" stop-color="hsl(${(h + 50) % 360},55%,14%)"/></linearGradient></defs><rect width="1280" height="720" fill="url(#g)"/><text x="640" y="390" font-family="Arial, sans-serif" font-weight="700" font-size="72" fill="rgba(255,255,255,.85)" text-anchor="middle">${title.replace(/&/g, '&amp;')}</text></svg>`)}`;
}

const OWN_FROM = MARKETING ? MKT_OWN : 21; // first scheduled channel
const T1_COUNT = MARKETING ? MKT_OWN : 22;
const T1_NAME = MARKETING ? 'Home tuner' : '10 Play';
const T2_NAME = MARKETING ? 'Scheduled channels' : 'Tunarr';
export const CHANNELS: Channel[] = NAMES.map((name, i) => ({
  id: String(i + 1),
  tunerId: (MARKETING ? i < OWN_FROM : i < 22) ? '1' : '2',
  tunerName: (MARKETING ? i < OWN_FROM : i < 22) ? T1_NAME : T2_NAME,
  number: String((MARKETING ? i < OWN_FROM : i < 22) ? i + 1 : 100 + i - OWN_FROM),
  name,
  logo: logoOf(name.replace(/^Tunarr /, ''), true),
  hd: i % 3 === 0,
  groupTitle: null,
  enabled: true,
  favourite: MARKETING ? i === 0 || i === 3 || i === 15 : i === 0 || i === 13,
  network: networkOf(name, i >= OWN_FROM),
  // a few tried channels, from always working to never
  ...(i % 4 === 1 ? { health: { score: [0.97, 0.74, 0.42, 0.06][(i >> 2) % 4], samples: 6, label: ['Works', 'Usually works', 'Often fails', 'Not working'][(i >> 2) % 4] } } : {}),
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
    if (MARKETING) {
      const pool = mktPool(c.name);
      const show = pool[Math.floor(r() * pool.length)];
      const film = show.cat === 'Movie';
      const ep = 1 + Math.floor(r() * 12);
      list.push({
        id: String(pid++), channelId: c.id, start: new Date(t).toISOString(), stop: new Date(t + len).toISOString(), title: show.title,
        subtitle: film ? null : `Episode ${ep}`, description: show.blurb, episodeNum: film ? null : `S0${1 + Math.floor(r() * 3)}E${String(ep).padStart(2, '0')}`,
        categories: [show.cat], icon: show.art ? artUrls(show.art).backdrop : null, isNew: !film && r() < 0.3, isPremiere: film && r() < 0.15, recordingId: null, recordingState: null,
      });
      t += len;
      continue;
    }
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
      categories: [ART[title] ?? ['Drama', 'Comedy', 'News', 'Sport', 'Kids'][Math.floor(r() * 5)]],
      icon: ART[title] ? artOf(title) : null,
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
const RULES: Rule[] = [{ id: '1', kind: 'series', title: MARKETING ? 'Tiny Explorers' : 'Bluey', keyword: null, channelId: null, newOnly: false, padBeforeSecs: 60, padAfterSecs: 180, keepLast: 5, enabled: true }];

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
  addRecording(upcoming[200], 'conflict', MARKETING ? 'Scheduled channels has no free tuner slot (4): also recording Night Owls (Late Cinema)' : 'Tunarr has no free tuner slot (4): also recording Taskmaster (Tunarr Sitcoms)');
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
    return json({ enabled: true, canPlay: true, canRecord: true, tuners: [{ id: '1', name: T1_NAME, tunerCount: 2, inUse: 0, recordings: 0, enabled: true, channels: T1_COUNT }, { id: '2', name: T2_NAME, tunerCount: 4, inUse: 0, recordings: 0, enabled: true, channels: CHANNELS.length - T1_COUNT }] });
  }
  if (method === 'GET' && path === '/livetv/channels') {
    // as the server: filters, then a page (limit/offset, or the page around a channel)
    const withNN = q.get('nowNext') === 'true';
    const words = (q.get('q') ?? '').toLowerCase().split(/\s+/).filter(Boolean);
    let list = CHANNELS.filter(
      (c) =>
        (!q.get('network') || c.network?.id === q.get('network')) &&
        (q.get('favourites') !== 'true' || c.favourite) &&
        words.every((w) => c.name.toLowerCase().includes(w) || c.number === w),
    );
    const total = list.length;
    const limit = Number(q.get('limit') ?? 0);
    let offset = Number(q.get('offset') ?? 0);
    const around = q.get('around');
    if (around && limit) offset = Math.max(0, list.findIndex((c) => c.id === around) - Math.floor(limit / 2));
    list = limit ? list.slice(offset, offset + limit) : list.slice(offset);
    return json({ items: list.map((c) => (withNN ? { ...c, ...nowNext(c.id) } : c)), total, offset });
  }
  if (method === 'GET' && (path === '/livetv/networks' || (m = /^\/livetv\/networks\/([^/]+)$/.exec(path)))) {
    const order = MARKETING ? ['beacon', 'kestrel', 'meridian', 'harbour', 'your-channels'] : ['seven', 'nine', 'ten', 'abc', 'sbs', 'your-channels'];
    const summaries = order.flatMap((id) => {
      const chans = CHANNELS.filter((c) => c.enabled && c.network?.id === id);
      if (!chans.length) return [];
      const withNow = chans.map((c) => ({ c, ...nowNext(c.id) }));
      return [{
        id, name: chans[0].network!.name, colour: chans[0].network!.colour, logo: MARKETING && id !== 'your-channels' ? logoOf(chans[0].network!.name) : chans[0].logo, logoChannelId: chans[0].id, channelCount: chans.length,
        onNowCount: withNow.filter((x) => x.now).length, thumbs: [...new Set(withNow.map((x) => x.now?.icon).filter((x): x is string => !!x))].slice(0, 3),
        channels: withNow.map((x) => ({ ...x.c, now: x.now, next: x.next })),
      }];
    });
    const per = Number(q.get('preview') ?? 0);
    if (path === '/livetv/networks') return json({ items: summaries.map(({ channels: c, ...n }) => (per ? { ...n, preview: c.slice(0, per) } : n)) });
    const one = summaries.find((n) => n.id === m![1]);
    if (!one) return json({ error: { code: 'not_found', message: 'no such network' } }, 404);
    const words = (q.get('q') ?? '').toLowerCase().split(/\s+/).filter(Boolean);
    const matching = one.channels.filter((c) => words.every((w) => c.name.toLowerCase().includes(w)));
    const limit = Number(q.get('limit') ?? 0);
    const offset = Number(q.get('offset') ?? 0);
    return json({ ...one, channels: limit ? matching.slice(offset, offset + limit) : matching.slice(offset), total: matching.length, categories: [] });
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
  { id: '1', name: T1_NAME, kind: 'hdhomerun', url: 'http://192.168.1.124:5005', xmltvUrl: null, tunerCount: 4, enabled: true, origin: 'config', lastRefreshAt: new Date(Date.now() - 600_000).toISOString(), lastError: null, channelCount: T1_COUNT, programmeCount: 1480, inUse: 1, liveViewers: 1, recordings: 0 },
  { id: '2', name: T2_NAME, kind: 'hdhomerun', url: 'http://192.168.1.124:8000', xmltvUrl: 'http://192.168.1.124:8000/api/xmltv.xml', tunerCount: 2, enabled: true, origin: 'admin', lastRefreshAt: new Date(Date.now() - 3_600_000).toISOString(), lastError: null, channelCount: CHANNELS.length - T1_COUNT, programmeCount: 4660, inUse: 0, liveViewers: 0, recordings: 0 },
  { id: '3', name: MARKETING ? 'Spare tuner' : '9Now', kind: 'hdhomerun', url: 'http://192.168.1.124:5006', xmltvUrl: null, tunerCount: 2, enabled: true, origin: 'config', lastRefreshAt: null, lastError: 'lineup.json answered 500 Internal Server Error', channelCount: 0, programmeCount: 0, inUse: 0, liveViewers: 0, recordings: 0 },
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
    const b = body as { enabled?: boolean };
    if (b.enabled !== undefined) c.enabled = b.enabled;
    return { status: 200, body: c };
  }
  return null;
}
