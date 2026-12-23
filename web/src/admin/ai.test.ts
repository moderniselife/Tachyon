import { describe, expect, it } from 'vitest';
import { buildUpdate, draftErrors, draftFromConfig, type AiConfig } from './ai';

const base: AiConfig = {
  killSwitch: false,
  configured: false,
  sttConfigured: false,
  llm: { provider: null, baseUrl: '', model: '', hasKey: false },
  stt: { provider: null, baseUrl: '', model: '', hasKey: false, language: '' },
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
