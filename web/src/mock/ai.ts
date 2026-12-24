import { API_BASE } from '../api/client';
import { search } from './data';
import { handleCoursesReview } from './coursesReview';

/** Mock of the AI endpoints: a server with every feature switched on. */

type Reply = { status: number; body?: unknown };
const ok = (body?: unknown): Reply => ({ status: body === undefined ? 204 : 200, body });

const LANGS = [
  { code: 'en', iso3: 'eng', name: 'English' },
  { code: 'es', iso3: 'spa', name: 'Spanish' },
  { code: 'fr', iso3: 'fre', name: 'French' },
  { code: 'de', iso3: 'ger', name: 'German' },
  { code: 'ja', iso3: 'jpn', name: 'Japanese' },
];

let preferred: string | null = null;
let dubLanguage: string | null = null;
let dubMix: 'duck' | 'voice' = 'duck';
const DUB_LANGS = [{ code: 'ar-EG', name: 'Arabic (Egyptian)', voice: 'ar-EG-SalmaNeural' }, { code: 'es', name: 'Spanish', voice: 'es-ES-ElviraNeural' }];
const dubStarted = new Map<string, number>();

interface Dub {
  languages: string[];
  voices: Record<string, string>;
  voiceCloning: boolean;
  leadSecs: number;
  preDub: { enabled: boolean; popularCount: number; schedule: string };
  firstSecondsOnDemand: number;
  kidsProfiles: boolean;
  cacheGb: number;
  cachePath: string;
  budgetUsd: number | null;
}

const KNOWN_LANGUAGES = [
  { code: 'en', name: 'English' }, { code: 'es', name: 'Spanish' }, { code: 'fr', name: 'French' }, { code: 'de', name: 'German' },
  { code: 'it', name: 'Italian' }, { code: 'pt', name: 'Portuguese' }, { code: 'ar', name: 'Arabic (Modern Standard)' },
  { code: 'ar-EG', name: 'Arabic (Egyptian)' }, { code: 'ja', name: 'Japanese' }, { code: 'ko', name: 'Korean' },
];

let dubCache = { files: 214, bytes: 3_400_000_000 };

interface Config {
  killSwitch: boolean;
  llm: { provider: string | null; baseUrl: string; model: string; hasKey: boolean };
  stt: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; language: string };
  posterLlm: { provider: string | null; baseUrl: string; model: string; hasKey: boolean };
  tts: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; voice: string; region: string };
  dubbing: Dub;
  timeoutSecs: number;
  sttTimeoutSecs: number;
  retries: number;
  features: Record<string, boolean>;
  budgets: Record<string, number | null>;
  autoApply: { enabled: boolean; threshold: number };
  spendCapUsd: number | null;
  reviewer: { enabled: boolean; threshold: number };
}

let cfg: Config = {
  killSwitch: false,
  llm: { provider: 'anthropic', baseUrl: '', model: 'claude-sonnet-4-5', hasKey: true },
  stt: { provider: 'openai-compatible', baseUrl: 'http://localhost:8080', model: 'whisper-1', hasKey: false, language: '' },
  posterLlm: { provider: null, baseUrl: '', model: '', hasKey: false },
  tts: { provider: 'openai-compatible', baseUrl: 'http://localhost:8880', model: 'kokoro', hasKey: false, voice: 'af_bella', region: '' },
  dubbing: {
    languages: ['en', 'es', 'fr', 'de', 'it', 'pt', 'ar-EG', 'ar'],
    voices: { 'ar-EG': 'ar-EG-SalmaNeural' },
    voiceCloning: false,
    leadSecs: 30,
    preDub: { enabled: false, popularCount: 20, schedule: '02:00-06:00' },
    firstSecondsOnDemand: 30,
    kidsProfiles: false,
    cacheGb: 20,
    cachePath: '',
    budgetUsd: 50,
  },
  timeoutSecs: 90,
  sttTimeoutSecs: 300,
  retries: 2,
  features: { subtitles: true, translation: true, organise: true, search: true, recap: true, posters: false, dubbing: false },
  budgets: { subtitles: 1200, translation: 3_000_000, organise: 500_000, search: 500_000, recap: 500_000, posters: 400_000 },
  autoApply: { enabled: false, threshold: 0.95 },
  spendCapUsd: 10,
  reviewer: { enabled: true, threshold: 0.85 },
};
const USED: Record<string, number> = { dubbing: 0, subtitles: 212, translation: 640_000, organise: 120_500, search: 18_200, recap: 9_400, posters: 0 };

function view() {
  const llmOn = !cfg.killSwitch && !!cfg.llm.provider;
  const sttOn = !cfg.killSwitch && !!cfg.stt.provider;
  const available: Record<string, boolean> = {};
  const usage: Record<string, unknown> = {};
  for (const f of Object.keys(cfg.features)) {
    available[f] = cfg.features[f] && (f === 'subtitles' ? sttOn : f === 'dubbing' ? sttOn && llmOn && !!cfg.tts.provider : llmOn);
    usage[f] = { inputTokens: 0, outputTokens: 0, audioSeconds: 0, requests: 12, used: USED[f], budget: cfg.budgets[f], unit: f === 'subtitles' ? 'audio minutes' : 'tokens' };
  }
  return {
    config: { ...cfg, ttsConfigured: !!cfg.tts.provider, dubbing: { ...cfg.dubbing, enabled: cfg.features.dubbing, knownLanguages: KNOWN_LANGUAGES }, posterLlm: { ...cfg.posterLlm, configured: !!cfg.posterLlm.provider && !!cfg.posterLlm.model }, configured: llmOn, sttConfigured: sttOn, available },
    usage: { month: new Date().toISOString().slice(0, 7), features: usage, spend: { usd: 3.42, capUsd: cfg.spendCapUsd, capReached: cfg.spendCapUsd !== null && cfg.spendCapUsd <= 3.42, priced: true } },
    proposals: { pending: proposals.filter((p) => p.status === 'pending').length, accepted: proposals.filter((p) => p.status === 'accepted').length, rejected: proposals.filter((p) => p.status === 'rejected').length, undone: proposals.filter((p) => p.status === 'undone').length },
  };
}

interface MockProposal {
  id: number;
  status: 'pending' | 'accepted' | 'rejected' | 'undone';
  reason: string;
  fileId: number;
  path: string;
  source: string | null;
  current: { id: number; name: string; kind: string; year: number | null } | null;
  proposal: Record<string, unknown>;
  confidence: number;
  explanation: string;
  model: string;
  auto: boolean;
  createdAt: string;
  decidedAt: string | null;
}
const now = Date.now();
const proposals: MockProposal[] = [
  { id: 1, status: 'pending', reason: 'misfiled', fileId: 101, path: '/media/Movies/Fargo.S01E03.1080p.mkv', source: 'NAS', current: { id: 40, name: 'Fargo', kind: 'movie', year: 1996 }, proposal: { action: 'create', kind: 'episode', show: { name: 'Fargo', year: 2014 }, season: 1, episode: 3 }, confidence: 0.93, explanation: 'The file name has an episode code and the Movies copy of Fargo is the 1996 film.', model: 'claude-sonnet-4-5', auto: false, createdAt: new Date(now - 3_600_000).toISOString(), decidedAt: null },
  { id: 2, status: 'pending', reason: 'unmatched', fileId: 102, path: '/media/Downloads/the.expanse.s02e05.web.mkv', source: 'NAS', current: null, proposal: { action: 'match', titleId: 55, titleName: 'The Expanse', season: 2, episode: 5 }, confidence: 0.78, explanation: 'Matches the existing show The Expanse.', model: 'claude-sonnet-4-5', auto: false, createdAt: new Date(now - 7_200_000).toISOString(), decidedAt: null },
  { id: 3, status: 'pending', reason: 'low-confidence', fileId: 103, path: '/media/Movies/Alien (1979) [Directors Cut].mkv', source: 'NAS', current: { id: 61, name: 'Aliens', kind: 'movie', year: 1986 }, proposal: { action: 'match', titleId: 62, titleName: 'Alien', year: 1979 }, confidence: 0.55, explanation: 'The year 1979 points at Alien, not Aliens.', model: 'claude-sonnet-4-5', auto: false, createdAt: new Date(now - 9_000_000).toISOString(), decidedAt: null },
];
const audit: unknown[] = [];

const RULE_WORDS: Array<[RegExp, Record<string, unknown>, string]> = [
  [/heist/i, { genres: ['Crime', 'Thriller'], keywords: ['heist'] }, 'heist'],
  [/horror/i, { genres: ['Horror'] }, 'horror'],
  [/comedy|funny/i, { genres: ['Comedy'] }, 'comedy'],
  [/anime/i, { genres: ['Animation'] }, 'anime'],
  [/sci-?fi|space/i, { genres: ['Science Fiction'] }, 'sci-fi'],
];

function sentenceToRules(text: string): Record<string, unknown> {
  const rules: Record<string, unknown> = {};
  for (const [re, r] of RULE_WORDS) if (re.test(text)) Object.assign(rules, r);
  const decade = /\b(19|20)(\d)0s\b/.exec(text);
  if (decade) {
    rules.yearMin = Number(`${decade[1]}${decade[2]}0`);
    rules.yearMax = Number(`${decade[1]}${decade[2]}9`);
  }
  if (/haven'?t (seen|watched)|unwatched|new to me/i.test(text)) rules.watched = 'unwatched';
  if (/top|best|highly rated/i.test(text)) rules.ratingMin = 7.5;
  return rules;
}

const generated = new Map<string, number>();
const recapText = 'Last time, the crew found out the shipment never left the harbour, and Marta realised the person she trusted had been reading her messages. The episode ended with the two of them agreeing to meet at the old depot.';

export function handleAi(method: string, path: string, q: URLSearchParams, body: unknown): Reply | null {
  const b = (body ?? {}) as Record<string, any>; // eslint-disable-line @typescript-eslint/no-explicit-any
  let m: RegExpExecArray | null;

  if (method === 'GET' && path === '/ai/status') return ok({ enabled: true, features: { ...cfg.features }, languages: LANGS });
  if (method === 'GET' && path === '/preferences') return ok({ subtitleLanguage: preferred, dubLanguage, dubMix });
  if (method === 'PUT' && path === '/preferences') {
    if ('subtitleLanguage' in b) preferred = typeof b.subtitleLanguage === 'string' ? b.subtitleLanguage : null;
    if ('dubLanguage' in b) dubLanguage = typeof b.dubLanguage === 'string' ? b.dubLanguage : null;
    if (b.dubMix === 'duck' || b.dubMix === 'voice') dubMix = b.dubMix;
    return ok({ subtitleLanguage: preferred, dubLanguage, dubMix });
  }
  if (method === 'GET' && path === '/ai/dub/languages') {
    const on = cfg.features.dubbing;
    return ok({
      enabled: on, languages: on ? DUB_LANGS : [], preferred: { language: dubLanguage, mix: dubMix },
      mixes: [{ id: 'duck', name: 'With the original sound underneath' }, { id: 'voice', name: 'Voices only' }],
    });
  }
  if (method === 'POST' && path === '/ai/dub/start') {
    dubStarted.set(String(b.session), Date.now());
    return ok({ state: 'preparing', leadSecs: 0, etaSecs: 20, error: null, language: b.language, mix: b.mix ?? dubMix, reloadPlaylist: false });
  }
  if (method === 'GET' && (m = /^\/ai\/dub\/([^/]+)\/status$/.exec(path))) {
    const age = (Date.now() - (dubStarted.get(m[1]) ?? 0)) / 1000;
    return ok({ state: age > 20 ? 'ready' : 'preparing', leadSecs: age > 20 ? 30 : 0, etaSecs: Math.max(0, Math.round(20 - age)), error: null, language: dubLanguage ?? 'ar-EG', mix: dubMix });
  }
  if (method === 'POST' && path === '/ai/search') {
    const text = String(b.query ?? '');
    const rules = sentenceToRules(text);
    if (Object.keys(rules).length === 0) return ok({ mode: 'text', fallback: true, reason: 'the model could not turn that into rules', items: search(text) });
    return ok({ mode: 'ai', rules, explanation: 'Looked for matching genres, years and what you have not watched yet.', items: search('a').slice(0, 12) });
  }
  if (method === 'GET' && /^\/titles\/[^/]+\/recap$/.test(path)) return ok({ available: true, text: recapText, cached: true });
  if (method === 'POST' && path === '/ai/subtitles/translate') {
    const lang = String(b.language ?? 'es');
    const from = Number(b.from ?? 0);
    const slot = LANGS.findIndex((l) => l.code === lang);
    const index = 3000 + Math.max(0, slot) * 50;
    const file = `tr-${from}-${lang}.vtt`;
    generated.set(`${b.session}/${file}`, Date.now());
    const name = LANGS.find((l) => l.code === lang)?.name ?? lang;
    return ok({ index, language: LANGS[Math.max(0, slot)].iso3, title: `${name} (AI translation)`, codec: 'webvtt', url: `${API_BASE}/ai/subtitles/${b.session}/${file}`, external: true, forced: false, default: false, generated: 'ai-translation', state: 'pending' });
  }

  const coursesReply = handleCoursesReview(method, path, q);
  if (coursesReply) return coursesReply;
  if (!path.startsWith('/admin/ai')) return null;
  const p = path.slice('/admin/ai'.length);
  if (method === 'GET' && p === '/config') return ok(view());
  if (method === 'PUT' && p === '/config') {
    const next = structuredClone(cfg);
    if (typeof b.killSwitch === 'boolean') next.killSwitch = b.killSwitch;
    for (const s of ['llm', 'stt', 'posterLlm', 'tts'] as const) {
      const u = b[s];
      if (!u) continue;
      if ('provider' in u) next[s].provider = u.provider || null;
      for (const k of ['baseUrl', 'model', 'language', 'voice', 'region']) if (k in u && k in next[s]) (next[s] as Record<string, unknown>)[k] = u[k];
      if (u.clearKey) next[s].hasKey = false;
      else if (u.apiKey) next[s].hasKey = true;
    }
    for (const k of ['timeoutSecs', 'retries'] as const) if (typeof b[k] === 'number') next[k] = b[k];
    if (b.dubbing) {
      const { enabled, preDub, ...rest } = b.dubbing;
      if (typeof enabled === 'boolean') next.features.dubbing = enabled;
      Object.assign(next.dubbing, rest);
      Object.assign(next.dubbing.preDub, preDub ?? {});
    }
    Object.assign(next.features, b.features ?? {});
    Object.assign(next.budgets, b.budgets ?? {});
    Object.assign(next.autoApply, b.autoApply ?? {});
    if ('spendCapUsd' in b) next.spendCapUsd = b.spendCapUsd;
    Object.assign(next.reviewer, b.reviewer ?? {});
    cfg = next;
    return ok(view());
  }
  if (method === 'POST' && p === '/test') {
    const out: Record<string, unknown> = {};
    if (b.target === 'posters') {
      const m = cfg.posterLlm.provider ? cfg.posterLlm : cfg.llm;
      out.posters = m.provider ? { ok: true, ms: 510, model: m.model, reply: 'ok' } : { ok: false, ms: 1, error: 'no language model is set up for posters' };
      return ok(out);
    }
    if (b.target === 'tts') {
      out.tts = cfg.tts.provider ? { ok: true, ms: 640, mime: 'audio/wav', bytes: 44, audio: 'UklGRiQAAABXQVZFZm10IBAAAAABAAEAQB8AAIA+AAACABAAZGF0YQAAAAA=' } : { ok: false, ms: 1, error: 'choose a text-to-speech provider and fill in what it needs' };
      return ok(out);
    }
    if (b.target !== 'stt') out.llm = cfg.llm.provider ? { ok: true, ms: 420, model: cfg.llm.model, reply: 'ok' } : { ok: false, ms: 1, error: 'no provider is configured' };
    if (b.target !== 'llm') out.stt = cfg.stt.provider ? { ok: true, ms: 310 } : { ok: false, ms: 1, error: 'no provider is configured' };
    return ok(out);
  }
  if (method === 'GET' && p === '/dub/cache') return ok({ ...dubCache, limitGb: cfg.dubbing.cacheGb, clonedVoices: cfg.dubbing.voiceCloning ? 4 : 0 });
  if (method === 'GET' && p === '/dub/predub') {
    const pd = cfg.dubbing.preDub;
    return ok({
      enabled: pd.enabled,
      popularCount: pd.popularCount,
      schedule: pd.schedule,
      readyDubs: pd.enabled ? 12 : 0,
      progress: pd.enabled
        ? { state: 'working', current: 'Dune (es)', chunksDone: 310, chunksTotal: 880, dubbed: 12, cached: 3, wanted: 40, message: '' }
        : { state: 'off', current: null, chunksDone: 0, chunksTotal: 0, dubbed: 0, cached: 0, wanted: 0, message: '' },
    });
  }
  if (method === 'DELETE' && p === '/dub/cache') {
    const gone = dubCache;
    dubCache = { files: 0, bytes: 0 };
    return ok(gone);
  }
  if (method === 'GET' && p === '/dub/voices') return ok({ voices: [{ id: 'af_bella', name: 'Bella', lang: 'en-US', gender: 'female' }, { id: 'ar-EG-SalmaNeural', name: 'Salma', lang: 'ar-EG', gender: 'Female' }] });
  if (method === 'GET' && p === '/proposals') {
    const want = q.get('status');
    const items = proposals.filter((x) => !want || want === 'all' || x.status === want);
    const counts = view().proposals;
    return ok({ items, counts });
  }
  if (method === 'POST' && (m = /^\/proposals\/(\d+)\/(accept|reject|undo)$/.exec(p))) {
    const row = proposals.find((x) => x.id === Number(m![1]));
    if (!row) return { status: 404, body: { error: { code: 'not_found', message: 'Proposal not found' } } };
    const action = m[2];
    if (action === 'undo' && row.status !== 'accepted') return { status: 409, body: { error: { code: 'conflict', message: 'Only an applied change can be undone' } } };
    if (action !== 'undo' && row.status !== 'pending') return { status: 409, body: { error: { code: 'conflict', message: 'Already decided' } } };
    row.status = action === 'accept' ? 'accepted' : action === 'reject' ? 'rejected' : 'undone';
    row.decidedAt = new Date().toISOString();
    if (action !== 'reject') audit.unshift({ id: audit.length + 1, proposalId: row.id, fileId: row.fileId, path: row.path, action: action === 'accept' ? 'accept' : 'undo', before: { titleId: row.current?.id ?? null }, after: { titleId: 900 + row.id, created: [] }, at: row.decidedAt, actor: 'admin' });
    return action === 'reject' ? ok() : ok({ ok: true });
  }
  if (method === 'GET' && p === '/reviewer') return ok({ enabled: cfg.reviewer.enabled, threshold: cfg.reviewer.threshold, checked: 1200, total: 4300, matched: 950, needYou: 250, toReview: proposals.filter((x) => x.status === 'pending').length, proposalsApplied: 41, lastRunAt: new Date(Date.now() - 90_000).toISOString(), lastResult: 'looked at 48, matched 31, merged 2, 15 left for you', spendUsd: 3.42, capUsd: cfg.spendCapUsd, capReached: false, pace: { parallel: 4, inFlight: 3, waitingSecs: 0, pushedBack: 0 } });
  if (method === 'POST' && p === '/organise/scan') return { status: 202, body: { started: true } };
  if (method === 'GET' && p === '/organise/status') return ok({ running: false, last: { reviewed: 14, queued: 3, autoApplied: 0, undecided: 9, failed: 0, stopped: null } });
  if (method === 'GET' && p === '/audit') return ok({ items: audit });
  if (method === 'POST' && p === '/collection-rules') {
    const sentence = String(b.sentence ?? '');
    const rules = sentenceToRules(sentence);
    if (Object.keys(rules).length === 0) return { status: 422, body: { error: { code: 'unprocessable', message: 'The model could not turn that into rules. Try describing genres, years or ratings.' } } };
    const name = sentence.replace(/^\w/, (c) => c.toUpperCase()).slice(0, 60);
    return ok({ rules, name, explanation: 'Built from the genres, years and watch state in your sentence.', count: 18 });
  }
  return null;
}

/** GET /ai/subtitles/:session/:file: a WebVTT that grows for a few seconds, like the real thing. */
export function aiSubtitleResponse(path: string): Response | null {
  const m = /^\/ai\/subtitles\/([^/]+)\/([^/]+\.vtt)$/.exec(path);
  if (!m) return null;
  const key = `${m[1]}/${m[2]}`;
  if (!generated.has(key)) generated.set(key, Date.now());
  const progress = Math.min(1, (Date.now() - (generated.get(key) ?? 0)) / 6000);
  const translated = m[2].startsWith('tr-');
  const cues = Math.max(1, Math.round(progress * 6));
  let text = 'WEBVTT\n\n';
  for (let i = 0; i < cues; i++) {
    const s = 2 + i * 8;
    text += `00:00:${String(s).padStart(2, '0')}.000 --> 00:00:${String(s + 6).padStart(2, '0')}.000\n${translated ? 'Subtitulo traducido por IA' : 'AI transcription'} (mock cue ${i + 1})\n\n`;
  }
  return new Response(text, {
    status: 200,
    headers: { 'Content-Type': 'text/vtt; charset=utf-8', 'x-tachyon-ai-state': progress >= 1 ? 'done' : 'running', 'x-tachyon-ai-progress': progress.toFixed(3) },
  });
}
