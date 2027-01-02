// Mock subtitle providers: search, downloads that become subtitle tracks of a title's play sessions,
// the day's quota, and the admin config. Mirrors /api/v1/subtitles and /api/v1/admin/subtitles.
import type { SubtitlesConfigInput } from '../api/subtitles';
import type { PlaySubtitle } from '../api/types';

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });

const QUOTA = 5;
let config = {
  enabled: true,
  hasKey: true,
  username: 'joe',
  hasPassword: true,
  subdl: { enabled: false, hasKey: false },
  gestdown: { enabled: true },
  subsource: { enabled: false, hasKey: false },
};
let remaining = QUOTA;

interface Release {
  osFileId: number;
  release: string;
  downloads: number;
  fps: number | null;
  hearingImpaired?: boolean;
  machineTranslated?: boolean;
  aiTranslated?: boolean;
  trusted?: boolean;
}

const RELEASES: Release[] = [
  { osFileId: 9101, release: 'Movie.2019.1080p.BluRay.x264-GRP', downloads: 18250, fps: 23.976, trusted: true },
  { osFileId: 9102, release: 'Movie.2019.WEB-DL.x264', downloads: 4120, fps: null, hearingImpaired: true },
  { osFileId: 9103, release: '', downloads: 905, fps: null, machineTranslated: true },
  { osFileId: 9104, release: 'Movie.2019.HDTV.x264', downloads: 230, fps: 25, aiTranslated: true },
];

/** Human-made and trusted first, machine and AI translations last, then the most downloaded. */
function ranked(): Release[] {
  const machine = (r: Release) => (r.machineTranslated || r.aiTranslated ? 1 : 0);
  return [...RELEASES].sort((a, b) => machine(a) - machine(b) || Number(!!b.trusted) - Number(!!a.trusted) || b.downloads - a.downloads);
}

const ISO3: Record<string, string> = { en: 'eng', es: 'spa', fr: 'fre', de: 'ger', it: 'ita', pt: 'por', ja: 'jpn', ko: 'kor', zh: 'chi', ru: 'rus', nl: 'dut', sv: 'swe' };

/** Downloads per title: each becomes a track `OS <release>` from index 2000 in the title's sessions. */
const saved = new Map<string, { index: number; release: string; language: string }[]>();

const vtt = (text: string) => `data:text/vtt;charset=utf-8,${encodeURIComponent(`WEBVTT\n\n00:00:01.000 --> 00:00:30.000\n${text}\n`)}`;

/** The OpenSubtitles tracks a play session of this title carries. */
export function downloadedSubtitles(titleId: string): PlaySubtitle[] {
  return (saved.get(titleId) ?? []).map((d) => ({
    index: d.index,
    language: ISO3[d.language] ?? d.language,
    title: `OS ${d.release || 'Unnamed'}`,
    codec: 'webvtt',
    url: vtt(`OpenSubtitles ${d.release || 'subtitle'} (mock)`),
    external: true,
    forced: false,
    default: false,
  }));
}

export function handleSubtitles(method: string, path: string, q: URLSearchParams, body: unknown): Response | null {
  if (method === 'GET' && path === '/subtitles/status') return json({ enabled: config.enabled });

  let m: RegExpExecArray | null;
  if (method === 'GET' && /^\/titles\/[^/]+\/subtitles\/search$/.test(path)) {
    if (!config.enabled) return json({ error: { code: 'not_found', message: 'OpenSubtitles is not set up' } }, 404);
    const lang = (q.get('lang') ?? 'en').split(',')[0];
    return json({
      items: ranked().map((r) => ({
        osFileId: r.osFileId,
        language: lang,
        release: r.release,
        downloads: r.downloads,
        hearingImpaired: !!r.hearingImpaired,
        machineTranslated: !!r.machineTranslated,
        aiTranslated: !!r.aiTranslated,
        trusted: !!r.trusted,
        fps: r.fps,
        provider: 'OpenSubtitles',
      })),
    });
  }

  if (method === 'POST' && (m = /^\/titles\/([^/]+)\/subtitles\/download$/.exec(path))) {
    const b = (body ?? {}) as { osFileId?: number; language?: string };
    const hit = RELEASES.find((r) => r.osFileId === b.osFileId);
    if (!hit) return json({ error: { code: 'not_found', message: 'That subtitle is not on OpenSubtitles' } }, 404);
    if (remaining <= 0) return json({ error: { code: 'quota', message: 'The daily OpenSubtitles download limit is used up' } }, 503);
    remaining -= 1;
    const titleId = m[1];
    const list = saved.get(titleId) ?? [];
    list.push({ index: 2000 + list.length, release: hit.release, language: b.language ?? 'en' });
    saved.set(titleId, list);
    const tomorrow = new Date();
    tomorrow.setUTCHours(24, 0, 0, 0);
    return json({ saved: true, remaining, resetTime: tomorrow.toISOString() });
  }

  if (method === 'GET' && path === '/admin/subtitles/config') return json(config);
  if (method === 'PUT' && path === '/admin/subtitles/config') {
    const b = (body ?? {}) as SubtitlesConfigInput;
    const keyed = (cur: { enabled: boolean; hasKey: boolean }, p?: { enabled?: boolean; apiKey?: string }) => {
      const hasKey = p?.apiKey !== undefined ? p.apiKey !== '' : cur.hasKey;
      return { enabled: p?.enabled ?? (p?.apiKey ? true : cur.enabled), hasKey };
    };
    config = {
      enabled: b.enabled ?? config.enabled,
      hasKey: b.apiKey !== undefined ? b.apiKey !== '' : config.hasKey,
      username: b.username ?? config.username,
      hasPassword: b.password !== undefined ? b.password !== '' : config.hasPassword,
      subdl: keyed(config.subdl, b.subdl),
      gestdown: { enabled: b.gestdown?.enabled ?? config.gestdown.enabled },
      subsource: keyed(config.subsource, b.subsource),
    };
    return json(config);
  }
  if (method === 'POST' && path === '/admin/subtitles/test') {
    const b = (body ?? {}) as { apiKey?: string };
    if (!(b.apiKey || config.hasKey)) return json({ ok: false, error: 'set the API key first' });
    if (!config.username) return json({ ok: true, account: false });
    return json({ ok: true, account: true, remaining });
  }
  return null;
}
