import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import type { ProposalDetail } from '../lib/ai';
import { useAct } from './api';

export type AiFeature = 'subtitles' | 'translation' | 'organise' | 'search' | 'recap' | 'posters';
export const AI_FEATURES: { key: AiFeature; label: string; description: string; unit: string }[] = [
  { key: 'subtitles', label: 'AI subtitles', description: 'Transcribe the audio of a file that has no subtitles in the viewer’s language (needs speech-to-text).', unit: 'audio minutes' },
  { key: 'translation', label: 'AI translation', description: 'Translate any text subtitle track into another language.', unit: 'tokens' },
  { key: 'organise', label: 'Organisation assistant', description: 'Works through unmatched titles and the review list all the time: matches what it is sure of, proposes fixes for the rest. Limited by the monthly spending cap, not by tokens.', unit: 'tokens' },
  { key: 'search', label: 'Natural-language search and collections', description: 'Turn “90s heist films we haven’t seen” into rules; make smart collections from a sentence.', unit: 'tokens' },
  { key: 'recap', label: '“Previously on” recaps', description: 'Spoiler-free recaps built from the episodes a profile has watched.', unit: 'tokens' },
  { key: 'posters', label: 'AI art direction for generated posters', description: 'A model that can see picks the frames, the layout, the title colour and writes a tagline for titles with no poster. Off, posters are still made, from the frames’ scores.', unit: 'tokens' },
];

export const LLM_PROVIDERS = [
  { id: 'anthropic', label: 'Anthropic (Claude)', hint: 'api.anthropic.com, needs an API key' },
  { id: 'openai', label: 'OpenAI', hint: 'api.openai.com, needs an API key' },
  { id: 'openai-compatible', label: 'OpenAI-compatible endpoint', hint: 'LM Studio, Ollama, OpenRouter, vLLM: set the base URL' },
  { id: 'anthropic-compatible', label: 'Anthropic-compatible endpoint', hint: 'A gateway that speaks the Messages API: set the base URL' },
] as const;

export const STT_PROVIDERS = [
  { id: 'openai', label: 'OpenAI Whisper', hint: 'api.openai.com, model whisper-1' },
  { id: 'openai-compatible', label: 'OpenAI-compatible endpoint', hint: '/v1/audio/transcriptions, for example faster-whisper-server' },
  { id: 'whisper-cpp', label: 'whisper.cpp server', hint: 'A local whisper.cpp server (/inference)' },
] as const;

export const TTS_PROVIDERS = [
  { id: 'openai', label: 'OpenAI', hint: 'api.openai.com, models tts-1, tts-1-hd, gpt-4o-mini-tts' },
  { id: 'openai-compatible', label: 'OpenAI-compatible endpoint', hint: '/v1/audio/speech: Kokoro-FastAPI, LocalAI, openedai-speech, OpenRouter-style gateways or another machine of yours. Set the base URL' },
  { id: 'elevenlabs', label: 'ElevenLabs', hint: 'Needs an API key. The only provider that can clone voices' },
  { id: 'azure', label: 'Azure Speech', hint: 'Key and region (for example westeurope). Has Egyptian Arabic voices' },
  { id: 'google', label: 'Google Cloud Text-to-Speech', hint: 'Needs an API key' },
  { id: 'piper', label: 'Piper (local)', hint: 'The base URL of its HTTP server' },
] as const;

export interface DubLanguage { code: string; name: string }

/** The `dubbing` settings; whether it is on at all is `enabled`. */
export interface DubConfig {
  enabled: boolean;
  languages: string[];
  voices: Record<string, string>;
  voiceCloning: boolean;
  leadSecs: number;
  preDub: { enabled: boolean; popularCount: number; schedule: string };
  firstSecondsOnDemand: number;
  kidsProfiles: boolean;
  cacheGb: number;
  cachePath: string;
  /** Dollars a month for dubbing alone; null = no limit of its own. */
  budgetUsd: number | null;
  knownLanguages: DubLanguage[];
}

/** What the server shows of the AI settings. Keys are never included, only `hasKey`. */
export interface AiConfig {
  killSwitch: boolean;
  configured: boolean;
  sttConfigured: boolean;
  llm: { provider: string | null; baseUrl: string; model: string; hasKey: boolean };
  stt: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; language: string };
  ttsConfigured: boolean;
  tts: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; voice: string; region: string };
  dubbing: DubConfig;
  /** Generated posters' own model and key; empty means they use `llm`. */
  posterLlm: { provider: string | null; baseUrl: string; model: string; hasKey: boolean; configured: boolean };
  timeoutSecs: number;
  sttTimeoutSecs: number;
  retries: number;
  features: Record<AiFeature, boolean> & { dubbing?: boolean };
  budgets: Record<AiFeature, number | null>;
  available: Record<AiFeature, boolean> & { dubbing?: boolean };
  autoApply: { enabled: boolean; threshold: number };
  /** What every model call together may cost in a month, in US dollars; null = no cap. */
  spendCapUsd: number | null;
  /** The match assistant: works through unmatched titles and To review all the time. */
  reviewer: { enabled: boolean; threshold: number };
}

export interface AiUsageEntry {
  inputTokens: number;
  outputTokens: number;
  audioSeconds: number;
  requests: number;
  used: number;
  budget: number | null;
  unit: string;
  /** What this feature's calls cost this month. */
  costUsd?: number;
}

export interface AiSpend {
  usd: number;
  capUsd: number | null;
  capReached: boolean;
  /** False when the model has no known price (then spending is not counted). */
  priced: boolean;
}

export interface AiConfigResponse {
  config: AiConfig;
  usage: { month: string; features: Record<AiFeature, AiUsageEntry> & { dubbing?: AiUsageEntry }; spend?: AiSpend };
  proposals: { pending: number; accepted: number; rejected: number; undone: number };
}

export interface AiDraft {
  killSwitch: boolean;
  llm: { provider: string; baseUrl: string; model: string; apiKey: string; clearKey: boolean };
  stt: { provider: string; baseUrl: string; model: string; apiKey: string; language: string; clearKey: boolean };
  posterLlm: { provider: string; baseUrl: string; model: string; apiKey: string; clearKey: boolean };
  tts: { provider: string; baseUrl: string; model: string; apiKey: string; voice: string; region: string; clearKey: boolean };
  dubbing: DubDraft;
  timeoutSecs: string;
  retries: string;
  features: Record<AiFeature, boolean>;
  /** Empty = no limit. */
  budgets: Record<AiFeature, string>;
  autoApply: { enabled: boolean; threshold: string };
  /** Dollars; empty = no cap. */
  spendCap: string;
  reviewer: { enabled: boolean; threshold: string };
}

export interface DubDraft {
  enabled: boolean;
  languages: string[];
  voices: Record<string, string>;
  voiceCloning: boolean;
  leadSecs: string;
  preDubEnabled: boolean;
  popularCount: string;
  schedule: string;
  firstSecondsOnDemand: string;
  kidsProfiles: boolean;
  cacheGb: string;
  cachePath: string;
  /** Dollars; empty = no limit. */
  budgetUsd: string;
}

export function draftFromConfig(c: AiConfig): AiDraft {
  const budgets = {} as Record<AiFeature, string>;
  for (const f of AI_FEATURES) budgets[f.key] = c.budgets[f.key] === null ? '' : String(c.budgets[f.key]);
  return {
    killSwitch: c.killSwitch,
    llm: { provider: c.llm.provider ?? '', baseUrl: c.llm.baseUrl, model: c.llm.model, apiKey: '', clearKey: false },
    stt: { provider: c.stt.provider ?? '', baseUrl: c.stt.baseUrl, model: c.stt.model, apiKey: '', language: c.stt.language, clearKey: false },
    posterLlm: { provider: c.posterLlm.provider ?? '', baseUrl: c.posterLlm.baseUrl, model: c.posterLlm.model, apiKey: '', clearKey: false },
    tts: { provider: c.tts.provider ?? '', baseUrl: c.tts.baseUrl, model: c.tts.model, apiKey: '', voice: c.tts.voice, region: c.tts.region, clearKey: false },
    dubbing: {
      enabled: c.dubbing.enabled,
      languages: [...c.dubbing.languages],
      voices: { ...c.dubbing.voices },
      voiceCloning: c.dubbing.voiceCloning,
      leadSecs: String(c.dubbing.leadSecs),
      preDubEnabled: c.dubbing.preDub.enabled,
      popularCount: String(c.dubbing.preDub.popularCount),
      schedule: c.dubbing.preDub.schedule,
      firstSecondsOnDemand: String(c.dubbing.firstSecondsOnDemand),
      kidsProfiles: c.dubbing.kidsProfiles,
      cacheGb: String(c.dubbing.cacheGb),
      cachePath: c.dubbing.cachePath,
      budgetUsd: c.dubbing.budgetUsd === null ? '' : String(c.dubbing.budgetUsd),
    },
    timeoutSecs: String(c.timeoutSecs),
    retries: String(c.retries),
    features: { ...c.features },
    budgets,
    autoApply: { enabled: c.autoApply.enabled, threshold: String(c.autoApply.threshold) },
    spendCap: c.spendCapUsd === null ? '' : String(c.spendCapUsd),
    reviewer: { enabled: c.reviewer.enabled, threshold: String(c.reviewer.threshold) },
  };
}

const wholeNumber = (s: string) => /^\d+$/.test(s.trim());

/** What is wrong with a draft, by field; empty when it can be saved. */
export function draftErrors(d: AiDraft): Record<string, string> {
  const e: Record<string, string> = {};
  const url = (k: string, v: string) => {
    if (v.trim() && !/^https?:\/\/\S+$/.test(v.trim())) e[k] = 'Start with http:// or https://';
  };
  url('llm.baseUrl', d.llm.baseUrl);
  url('stt.baseUrl', d.stt.baseUrl);
  url('posterLlm.baseUrl', d.posterLlm.baseUrl);
  url('tts.baseUrl', d.tts.baseUrl);
  if (d.tts.apiKey && /\s/.test(d.tts.apiKey.trim())) e['tts.apiKey'] = 'That does not look like an API key.';
  const dub = d.dubbing;
  const range = (k: string, v: string, lo: number, hi: number, what: string) => {
    if (!wholeNumber(v) || Number(v) < lo || Number(v) > hi) e[k] = `${what}: between ${lo} and ${hi}.`;
  };
  range('dubbing.leadSecs', dub.leadSecs, 12, 90, 'Seconds ahead');
  range('dubbing.firstSecondsOnDemand', dub.firstSecondsOnDemand, 8, 120, 'First seconds');
  range('dubbing.cacheGb', dub.cacheGb, 1, 100000, 'Cache size in GB');
  range('dubbing.popularCount', dub.popularCount, 0, 500, 'Titles');
  if (!/^(anytime|([01]\d|2[0-3]):[0-5]\d-([01]\d|2[0-3]):[0-5]\d)$/.test(dub.schedule.trim())) e['dubbing.schedule'] = 'Like 02:00-06:00, or anytime.';
  if (dub.cachePath.trim() && !/^(\/|[A-Za-z]:\\)/.test(dub.cachePath.trim())) e['dubbing.cachePath'] = 'A full path, such as /mnt/storage/dubbing.';
  if (dub.cachePath.includes('..')) e['dubbing.cachePath'] = 'A full path without "..".';
  if (dub.budgetUsd.trim() && !/^\d+(\.\d{1,2})?$/.test(dub.budgetUsd.trim())) e['dubbing.budgetUsd'] = 'An amount in dollars such as 50, or leave empty for no limit.';
  if (d.posterLlm.apiKey && /\s/.test(d.posterLlm.apiKey.trim())) e['posterLlm.apiKey'] = 'That does not look like an API key.';
  if (d.llm.apiKey && /\s/.test(d.llm.apiKey.trim())) e['llm.apiKey'] = 'That does not look like an API key.';
  if (d.stt.apiKey && /\s/.test(d.stt.apiKey.trim())) e['stt.apiKey'] = 'That does not look like an API key.';
  if (!wholeNumber(d.timeoutSecs) || Number(d.timeoutSecs) < 5 || Number(d.timeoutSecs) > 600) e.timeoutSecs = 'Between 5 and 600 seconds.';
  if (!wholeNumber(d.retries) || Number(d.retries) > 6) e.retries = 'Between 0 and 6.';
  for (const f of AI_FEATURES) if (d.budgets[f.key].trim() && !wholeNumber(d.budgets[f.key])) e[`budgets.${f.key}`] = 'A whole number, or leave empty for no limit.';
  const t = Number(d.autoApply.threshold);
  if (!Number.isFinite(t) || t < 0.5 || t > 1) e.threshold = 'Between 0.5 and 1.';
  if (d.spendCap.trim() && !(/^\d+(\.\d{1,2})?$/.test(d.spendCap.trim()))) e.spendCap = 'An amount in dollars such as 10 or 7.50, or leave empty for no cap.';
  const rt = Number(d.reviewer.threshold);
  if (!Number.isFinite(rt) || rt < 0.5 || rt > 1) e.reviewerThreshold = 'Between 0.5 and 1.';
  return e;
}

const sameList = (a: string[], b: string[]) => a.length === b.length && a.every((x, i) => x === b[i]);
const sameVoices = (a: Record<string, string>, b: Record<string, string>) => {
  const ka = Object.keys(a).filter((k) => a[k].trim());
  const kb = Object.keys(b).filter((k) => b[k].trim());
  return ka.length === kb.length && ka.every((k) => (a[k] ?? '').trim() === (b[k] ?? '').trim());
};

/** The `dubbing` part of the update: only what changed. */
export function dubbingUpdate(d: DubDraft, c: DubConfig): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (d.enabled !== c.enabled) out.enabled = d.enabled;
  if (!sameList(d.languages, c.languages)) out.languages = d.languages;
  if (!sameVoices(d.voices, c.voices)) {
    const v: Record<string, string> = {};
    for (const [k, x] of Object.entries(d.voices)) if (x.trim() && d.languages.includes(k)) v[k] = x.trim();
    out.voices = v;
  }
  if (d.voiceCloning !== c.voiceCloning) out.voiceCloning = d.voiceCloning;
  if (d.kidsProfiles !== c.kidsProfiles) out.kidsProfiles = d.kidsProfiles;
  if (Number(d.leadSecs) !== c.leadSecs) out.leadSecs = Number(d.leadSecs);
  if (Number(d.firstSecondsOnDemand) !== c.firstSecondsOnDemand) out.firstSecondsOnDemand = Number(d.firstSecondsOnDemand);
  if (Number(d.cacheGb) !== c.cacheGb) out.cacheGb = Number(d.cacheGb);
  if (d.cachePath.trim() !== c.cachePath) out.cachePath = d.cachePath.trim();
  const budget = d.budgetUsd.trim() === '' ? null : Number(d.budgetUsd);
  if (budget !== c.budgetUsd) out.budgetUsd = budget;
  const pre: Record<string, unknown> = {};
  if (d.preDubEnabled !== c.preDub.enabled) pre.enabled = d.preDubEnabled;
  if (Number(d.popularCount) !== c.preDub.popularCount) pre.popularCount = Number(d.popularCount);
  if (d.schedule.trim() !== c.preDub.schedule) pre.schedule = d.schedule.trim();
  if (Object.keys(pre).length) out.preDub = pre;
  return out;
}

/** The body of PUT /admin/ai/config: only what changed. A key is sent only when one was typed. */
export function buildUpdate(d: AiDraft, c: AiConfig): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (d.killSwitch !== c.killSwitch) out.killSwitch = d.killSwitch;
  const section = (name: 'llm' | 'stt' | 'posterLlm' | 'tts', cur: AiConfig['llm'] | AiConfig['stt'] | AiConfig['posterLlm'] | AiConfig['tts'], now: AiDraft['llm'] | AiDraft['stt'] | AiDraft['posterLlm'] | AiDraft['tts']) => {
    const s: Record<string, unknown> = {};
    if (now.provider !== (cur.provider ?? '')) s.provider = now.provider;
    if (now.baseUrl.trim() !== cur.baseUrl) s.baseUrl = now.baseUrl.trim();
    if (now.model.trim() !== cur.model) s.model = now.model.trim();
    const nowText = now as unknown as Record<string, string | undefined>;
    const curText = cur as unknown as Record<string, string | undefined>;
    for (const k of ['language', 'voice', 'region']) {
      if (nowText[k] !== undefined && curText[k] !== undefined && nowText[k]!.trim() !== curText[k]) s[k] = nowText[k]!.trim();
    }
    if (now.clearKey) s.clearKey = true;
    else if (now.apiKey.trim()) s.apiKey = now.apiKey.trim();
    if (Object.keys(s).length) out[name] = s;
  };
  section('llm', c.llm, d.llm);
  section('stt', c.stt, d.stt);
  section('posterLlm', c.posterLlm, d.posterLlm);
  section('tts', c.tts, d.tts);
  const dubbing = dubbingUpdate(d.dubbing, c.dubbing);
  if (Object.keys(dubbing).length) out.dubbing = dubbing;
  if (Number(d.timeoutSecs) !== c.timeoutSecs) out.timeoutSecs = Number(d.timeoutSecs);
  if (Number(d.retries) !== c.retries) out.retries = Number(d.retries);
  const features: Record<string, boolean> = {};
  const budgets: Record<string, number | null> = {};
  for (const f of AI_FEATURES) {
    if (d.features[f.key] !== c.features[f.key]) features[f.key] = d.features[f.key];
    const b = d.budgets[f.key].trim() === '' ? null : Number(d.budgets[f.key]);
    if (b !== c.budgets[f.key]) budgets[f.key] = b;
  }
  if (Object.keys(features).length) out.features = features;
  if (Object.keys(budgets).length) out.budgets = budgets;
  const auto: Record<string, unknown> = {};
  if (d.autoApply.enabled !== c.autoApply.enabled) auto.enabled = d.autoApply.enabled;
  if (Number(d.autoApply.threshold) !== c.autoApply.threshold) auto.threshold = Number(d.autoApply.threshold);
  if (Object.keys(auto).length) out.autoApply = auto;
  const cap = d.spendCap.trim() === '' ? null : Number(d.spendCap);
  if (cap !== c.spendCapUsd) out.spendCapUsd = cap;
  const rev: Record<string, unknown> = {};
  if (d.reviewer.enabled !== c.reviewer.enabled) rev.enabled = d.reviewer.enabled;
  if (Number(d.reviewer.threshold) !== c.reviewer.threshold) rev.threshold = Number(d.reviewer.threshold);
  if (Object.keys(rev).length) out.reviewer = rev;
  return out;
}

export interface AiTestResult {
  llm?: { ok: boolean; ms: number; model?: string; reply?: string; error?: string };
  stt?: { ok: boolean; ms: number; error?: string };
  posters?: { ok: boolean; ms: number; model?: string; reply?: string; error?: string };
  /** `audio` is the spoken phrase, base64. */
  tts?: { ok: boolean; ms: number; mime?: string; bytes?: number; audio?: string; error?: string };
}

export interface DubCacheInfo { files: number; bytes: number; limitGb: number; clonedVoices: number }
/** Where pre-dubbing is. `state`: off, waiting, working, paused, budget, done or failed. */
export interface PreDubInfo {
  enabled: boolean;
  popularCount: number;
  schedule: string;
  /** Dubs ready ahead of time in the cache. */
  readyDubs: number;
  progress: { state: string; current: string | null; chunksDone: number; chunksTotal: number; dubbed: number; cached: number; wanted: number; message: string };
}

/** The plain words for the pre-dub line under the schedule. */
export function preDubLine(p: PreDubInfo): string {
  const g = p.progress;
  const ready = `${p.readyDubs.toLocaleString('en-US')} ${p.readyDubs === 1 ? 'dub' : 'dubs'} ready ahead of time`;
  switch (g.state) {
    case 'working':
      return `Working on ${g.current ?? 'the next title'}${g.chunksTotal ? ` (${Math.round((g.chunksDone / g.chunksTotal) * 100)}%)` : ''}. ${ready}.`;
    case 'paused': return `Paused: someone is watching. ${ready}.`;
    case 'budget': return `Stopped for the month: the share of the budget kept for pre-dubbing is used up. ${ready}.`;
    case 'done': return `Every popular title is dubbed. ${ready}.`;
    case 'failed': return `Stopped: ${g.message.replace(/^stopped: /, '') || 'a provider failed'}. ${ready}.`;
    case 'waiting': return `Waiting for the time window (${p.schedule}). ${ready}.`;
    default: return p.enabled ? `Waiting for the first run. ${ready}.` : `Off. ${ready}.`;
  }
}

export const useDubPreDub = (enabled: boolean) =>
  useQuery({ queryKey: ['admin', 'ai', 'dub-predub'], enabled, retry: false, refetchInterval: 15_000, queryFn: ({ signal }) => api.get<PreDubInfo>('/admin/ai/dub/predub', undefined, signal) });
export interface DubVoice { id: string; name: string; lang: string; gender: string | null }

export const useDubCache = () => useQuery({ queryKey: ['admin', 'ai', 'dub-cache'], queryFn: ({ signal }) => api.get<DubCacheInfo>('/admin/ai/dub/cache', undefined, signal), staleTime: 10_000, retry: false });
export const usePurgeDubCache = () =>
  useAct(() => api.del<{ files: number; bytes: number }>('/admin/ai/dub/cache'), [['admin', 'ai']], (r) => `Dubbing cache emptied: ${r.files} ${r.files === 1 ? 'file' : 'files'} removed.`);
export const useDubVoices = (lang: string, enabled: boolean) =>
  useQuery({ queryKey: ['admin', 'ai', 'dub-voices', lang], enabled, retry: false, staleTime: 60_000, queryFn: ({ signal }) => api.get<{ voices: DubVoice[] }>('/admin/ai/dub/voices', { lang }, signal) });

/** The match assistant's progress, for the line on Review. */
export interface ReviewerStatus {
  enabled: boolean;
  threshold: number;
  /** Titles it has settled or looked at, of `total` (those plus what it has still to ask about). */
  checked: number;
  total: number;
  matched: number;
  needYou: number;
  toReview: number;
  proposalsApplied: number;
  lastRunAt: string | null;
  lastResult: string | null;
  spendUsd: number;
  capUsd: number | null;
  capReached: boolean;
  pace: { parallel: number; inFlight: number; waitingSecs: number; pushedBack: number };
}

export const useReviewerStatus = () =>
  useQuery({ queryKey: ['admin', 'ai', 'reviewer'], queryFn: ({ signal }) => api.get<ReviewerStatus>('/admin/ai/reviewer', undefined, signal), refetchInterval: 15_000, staleTime: 5_000, retry: false });

export const useAiConfig = () => useQuery({ queryKey: ['admin', 'ai', 'config'], queryFn: ({ signal }) => api.get<AiConfigResponse>('/admin/ai/config', undefined, signal), staleTime: 5_000 });
export const useSaveAiConfig = () => useAct((body: Record<string, unknown>) => api.put<AiConfigResponse>('/admin/ai/config', body), [['admin', 'ai'], ['ai', 'status']], 'AI settings saved.');
export const useTestAi = () => useAct((body: Record<string, unknown>) => api.post<AiTestResult>('/admin/ai/test', body), []);

// ---- review queue ----

export type ProposalStatus = 'pending' | 'accepted' | 'rejected' | 'undone';

export interface Proposal {
  id: number;
  status: ProposalStatus;
  reason: 'unmatched' | 'misfiled' | 'low-confidence';
  fileId: number;
  path: string;
  source: string | null;
  current: { id: number; name: string | null; kind: string | null; year: number | null } | null;
  proposal: ProposalDetail;
  confidence: number;
  explanation: string;
  model: string | null;
  auto: boolean;
  createdAt: string;
  decidedAt: string | null;
}

export interface ProposalsResponse {
  items: Proposal[];
  counts: Record<ProposalStatus, number>;
}

export interface AuditItem {
  id: number;
  proposalId: number | null;
  fileId: number;
  path: string | null;
  action: 'accept' | 'auto-apply' | 'undo';
  before: { titleId?: number | null };
  after: { titleId?: number | null; created?: number[]; removed?: number[] };
  at: string;
  actor: string | null;
}

export interface ScanStatus {
  running: boolean;
  last: { reviewed: number; queued: number; autoApplied: number; undecided: number; failed: number; stopped: string | null } | null;
}

export const useProposals = (status: ProposalStatus, refetchInterval?: number) =>
  useQuery({ refetchInterval, queryKey: ['admin', 'ai', 'proposals', status], queryFn: ({ signal }) => api.get<ProposalsResponse>('/admin/ai/proposals', { status, limit: 100 }, signal), staleTime: 2_000 });
export const useAudit = () => useQuery({ queryKey: ['admin', 'ai', 'audit'], queryFn: ({ signal }) => api.get<{ items: AuditItem[] }>('/admin/ai/audit', undefined, signal), staleTime: 5_000 });
export const useScanStatus = () =>
  useQuery({ queryKey: ['admin', 'ai', 'scan'], queryFn: ({ signal }) => api.get<ScanStatus>('/admin/ai/organise/status', undefined, signal), refetchInterval: (q) => (q.state.data?.running ? 2000 : false), staleTime: 1000 });

const queue = [['admin', 'ai']];
export const useScan = () => useAct(() => api.post<{ started: boolean }>('/admin/ai/organise/scan'), queue, 'Scan started. New proposals appear as the model answers.');
export const useDecide = () =>
  useAct(
    ({ id, action }: { id: number; action: 'accept' | 'reject' | 'undo' }) => api.post(`/admin/ai/proposals/${id}/${action}`),
    [...queue, ['admin', 'dashboard'], ['libraries']],
    (_, v) => (v.action === 'accept' ? 'Applied.' : v.action === 'undo' ? 'Undone: the file is back where it was.' : 'Dismissed.'),
  );

/** A smart collection from a sentence (the collection editor). */
export const useSentenceRules = () => useAct((sentence: string) => api.post<{ rules: Record<string, unknown>; name: string; explanation: string; count: number }>('/admin/ai/collection-rules', { sentence }), []);
