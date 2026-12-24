import { describe, expect, it } from 'vitest';
import { buildUpdate, draftErrors, draftFromConfig, preDubLine, type AiConfig, type PreDubInfo } from './ai';

const base: AiConfig = {
  killSwitch: false,
  configured: false,
  sttConfigured: false,
  llm: { provider: null, baseUrl: '', model: '', hasKey: false },
  stt: { provider: null, baseUrl: '', model: '', hasKey: false, language: '' },
  ttsConfigured: false,
  tts: { provider: null, baseUrl: '', model: '', hasKey: false, voice: '', region: '' },
  dubbing: {
    enabled: false, languages: ['en', 'ar-EG'], voices: {}, voiceCloning: false, leadSecs: 30,
    preDub: { enabled: false, popularCount: 20, schedule: '02:00-06:00' }, firstSecondsOnDemand: 30, kidsProfiles: false,
    cacheGb: 20, cachePath: '', budgetUsd: 50, knownLanguages: [{ code: 'en', name: 'English' }],
  },
  posterLlm: { provider: null, baseUrl: '', model: '', hasKey: false, configured: false },
  timeoutSecs: 90,
  sttTimeoutSecs: 300,
  retries: 2,
  features: { subtitles: false, translation: false, organise: false, search: false, recap: false, posters: false },
  budgets: { subtitles: 1200, translation: 3000000, organise: 500000, search: 500000, recap: 500000, posters: 400000 },
  available: { subtitles: false, translation: false, organise: false, search: false, recap: false, posters: false },
  autoApply: { enabled: false, threshold: 0.95 },
  spendCapUsd: 10,
  reviewer: { enabled: true, threshold: 0.85 },
};

describe('AI settings draft', () => {
  it('sends the dubbing settings and the speech section only when they change', () => {
    const d = draftFromConfig(base);
    expect(buildUpdate(d, base)).toEqual({});
    d.tts.provider = 'azure';
    d.tts.region = 'westeurope';
    d.tts.apiKey = ' k ';
    d.dubbing.enabled = true;
    d.dubbing.languages = ['en', 'ar-EG', 'es'];
    d.dubbing.voices = { 'ar-EG': ' ar-EG-SalmaNeural ', es: '', fr: 'dropped' };
    d.dubbing.voiceCloning = true;
    d.dubbing.preDubEnabled = true;
    d.dubbing.popularCount = '10';
    d.dubbing.cacheGb = '200';
    d.dubbing.budgetUsd = '';
    expect(buildUpdate(d, base)).toEqual({
      tts: { provider: 'azure', region: 'westeurope', apiKey: 'k' },
      dubbing: {
        enabled: true, languages: ['en', 'ar-EG', 'es'], voices: { 'ar-EG': 'ar-EG-SalmaNeural' }, voiceCloning: true,
        cacheGb: 200, budgetUsd: null, preDub: { enabled: true, popularCount: 10 },
      },
    });
  });

  it('checks the dubbing fields', () => {
    const d = draftFromConfig(base);
    expect(draftErrors(d)).toEqual({});
    d.dubbing.leadSecs = '5';
    d.dubbing.schedule = 'late';
    d.dubbing.cachePath = 'relative';
    d.dubbing.cacheGb = '0';
    d.dubbing.budgetUsd = 'lots';
    d.tts.baseUrl = 'ftp://x';
    expect(Object.keys(draftErrors(d)).sort()).toEqual(['dubbing.budgetUsd', 'dubbing.cacheGb', 'dubbing.cachePath', 'dubbing.leadSecs', 'dubbing.schedule', 'tts.baseUrl']);
    d.dubbing = { ...draftFromConfig(base).dubbing, schedule: 'anytime', cachePath: '/mnt/big/dubbing' };
    d.tts.baseUrl = '';
    expect(draftErrors(d)).toEqual({});
  });

  it('sends the spending cap and the match assistant settings only when they change', () => {
    const d = draftFromConfig(base);
    d.spendCap = '25.50';
    d.reviewer.enabled = false;
    d.reviewer.threshold = '0.9';
    expect(buildUpdate(d, base)).toEqual({ spendCapUsd: 25.5, reviewer: { enabled: false, threshold: 0.9 } });
    d.spendCap = '  ';
    expect(buildUpdate(d, base).spendCapUsd).toBeNull();
    d.spendCap = 'ten';
    expect(draftErrors(d).spendCap).toBeTruthy();
    d.spendCap = '10';
    d.reviewer.threshold = '2';
    expect(draftErrors(d).reviewerThreshold).toBeTruthy();
  });

  it('sends nothing when nothing changed', () => {
    expect(buildUpdate(draftFromConfig(base), base)).toEqual({});
  });

  it('sends only what changed, and the key only when one was typed', () => {
    const d = draftFromConfig(base);
    d.llm.provider = 'anthropic';
    d.llm.model = ' claude-sonnet-4-5 ';
    d.llm.apiKey = ' sk-ant-123 ';
    d.features.search = true;
    d.budgets.search = '';
    d.autoApply.threshold = '0.9';
    expect(buildUpdate(d, base)).toEqual({
      llm: { provider: 'anthropic', model: 'claude-sonnet-4-5', apiKey: 'sk-ant-123' },
      features: { search: true },
      budgets: { search: null },
      autoApply: { threshold: 0.9 },
    });
  });

  it('gives posters their own model and key only when one is set', () => {
    const d = draftFromConfig(base);
    d.posterLlm.provider = 'openai';
    d.posterLlm.model = 'gpt-4o-mini';
    d.posterLlm.apiKey = 'sk-posters';
    d.features.posters = true;
    expect(buildUpdate(d, base)).toEqual({
      posterLlm: { provider: 'openai', model: 'gpt-4o-mini', apiKey: 'sk-posters' },
      features: { posters: true },
    });
    d.posterLlm.baseUrl = 'nope';
    expect(draftErrors(d)['posterLlm.baseUrl']).toBeTruthy();
  });

  it('keeps a saved key unless asked to remove it', () => {
    const saved: AiConfig = { ...base, llm: { provider: 'openai', baseUrl: '', model: 'gpt', hasKey: true } };
    const d = draftFromConfig(saved);
    d.llm.model = 'gpt-other';
    expect(buildUpdate(d, saved)).toEqual({ llm: { model: 'gpt-other' } });
    d.llm.clearKey = true;
    expect(buildUpdate(d, saved)).toEqual({ llm: { model: 'gpt-other', clearKey: true } });
  });

  it('never puts the key in the draft of a saved config', () => {
    const saved: AiConfig = { ...base, llm: { provider: 'openai', baseUrl: '', model: 'gpt', hasKey: true } };
    expect(JSON.stringify(draftFromConfig(saved))).not.toMatch(/sk-/);
    expect(draftFromConfig(saved).llm.apiKey).toBe('');
  });

  it('validates fields', () => {
    const d = draftFromConfig(base);
    expect(draftErrors(d)).toEqual({});
    d.llm.baseUrl = 'localhost:1234';
    d.timeoutSecs = '2';
    d.retries = '9';
    d.budgets.recap = '1.5';
    d.autoApply.threshold = '0.2';
    d.stt.apiKey = 'two words';
    expect(Object.keys(draftErrors(d)).sort()).toEqual(['budgets.recap', 'llm.baseUrl', 'retries', 'stt.apiKey', 'threshold', 'timeoutSecs']);
  });
});

describe('pre-dubbing line', () => {
  const info = (state: string, over: Partial<PreDubInfo['progress']> = {}, ready = 12): PreDubInfo => ({
    enabled: true,
    popularCount: 20,
    schedule: '02:00-06:00',
    readyDubs: ready,
    progress: { state, current: null, chunksDone: 0, chunksTotal: 0, dubbed: 0, cached: 0, wanted: 0, message: '', ...over },
  });

  it('says in plain words what it is doing', () => {
    expect(preDubLine(info('working', { current: 'Dune (es)', chunksDone: 310, chunksTotal: 880 }))).toBe('Working on Dune (es) (35%). 12 dubs ready ahead of time.');
    expect(preDubLine(info('paused'))).toContain('someone is watching');
    expect(preDubLine(info('budget'))).toContain('used up');
    expect(preDubLine(info('waiting'))).toContain('02:00-06:00');
    expect(preDubLine(info('done', {}, 1))).toBe('Every popular title is dubbed. 1 dub ready ahead of time.');
    expect(preDubLine(info('failed', { message: 'stopped: the provider is down' }))).toContain('Stopped: the provider is down');
    expect(preDubLine(info('off'))).toContain('Waiting for the first run');
  });
});

