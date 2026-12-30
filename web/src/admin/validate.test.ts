import { describe, expect, it } from 'vitest';
import { changedValues, secretStatus, settingError, showValue, toValue } from './pages/Settings';
import { hasErrors, validateLibrary, validateNumber, validatePassword, validatePublicUrl, validateUsername } from './validate';
import type { SettingItem } from './types';

const rule = { sources: ['a'], pathPrefixes: [], excludePrefixes: [], all: false };
const item = (over: Partial<SettingItem>): SettingItem => ({ key: 'k', label: 'K', group: 'general', type: 'int', description: '', value: 4, default: 4, restart: false, min: 1, max: 8, options: [], ...over });

describe('API keys', () => {
  const key = (over: Partial<SettingItem>) => item({ key: 'omdb_api_key', group: 'keys', type: 'secret', value: '', default: '', min: null, max: null, ...over });
  it('says where a key stands without showing it', () => {
    expect(secretStatus(key({}))).toBe('Not set');
    expect(secretStatus(key({ isSet: true }))).toBe('Set');
    // not even the last characters of it
    expect(secretStatus(key({ isSet: true, saved: true, hint: '\u2026ab12' }))).toBe('Set');
  });
  it('sends a pasted key, trimmed, and nothing when the box is empty', () => {
    expect(changedValues([key({})], { omdb_api_key: '  abc123  ' })).toEqual({ omdb_api_key: 'abc123' });
    expect(changedValues([key({ isSet: true, saved: true })], { omdb_api_key: '' })).toEqual({});
    expect(settingError(key({}), 'has space')).toBeTruthy();
    expect(settingError(key({}), 'abc123')).toBeNull();
  });
});

describe('validation', () => {
  it('validates a library', () => {
    expect(hasErrors(validateLibrary({ name: 'Movies', kind: 'movies', rules: [rule] }, ['a']))).toBe(false);
    expect(validateLibrary({ name: ' ', kind: 'movies', rules: [rule] }, ['a']).name).toBeTruthy();
    expect(validateLibrary({ name: 'x', kind: 'movies', rules: [] }, ['a']).rules).toBeTruthy();
    expect(validateLibrary({ name: 'x', kind: 'movies', rules: [{ ...rule, sources: [] }] }, ['a']).ruleErrors[0]).toMatch(/matches nothing/);
    expect(validateLibrary({ name: 'x', kind: 'movies', rules: [{ ...rule, sources: ['zzz'] }] }, ['a']).ruleErrors[0]).toMatch(/zzz/);
  });
  it('validates credentials', () => {
    expect(validateUsername('')).toBeTruthy();
    expect(validateUsername('joe')).toBeNull();
    expect(validatePassword('short')).toBeTruthy();
    expect(validatePassword('nine-char')).toBeTruthy();
    expect(validatePassword('ten-chars!')).toBeNull();
    expect(validatePassword('long enough')).toBeNull();
  });
  it('validates numbers and URLs', () => {
    expect(validateNumber('', {})).toBeTruthy();
    expect(validateNumber('2.5', { int: true })).toBeTruthy();
    expect(validateNumber('0', { min: 1 })).toMatch(/at least 1/);
    expect(validateNumber('9', { max: 8 })).toMatch(/at most 8/);
    expect(validateNumber('4', { min: 1, max: 8, int: true })).toBeNull();
    expect(validatePublicUrl('')).toBeNull();
    expect(validatePublicUrl('ftp://x')).toBeTruthy();
    expect(validatePublicUrl('https://tv.example.com')).toBeNull();
  });
});

describe('settings that may be left blank (automatic)', () => {
  const ceiling = item({ key: 'markers_per_hour', value: null, default: null, nullable: true, min: 0, max: 10000 });
  it('accepts blank, 0 and a number', () => {
    expect(settingError(ceiling, '')).toBeNull();
    expect(settingError(ceiling, '  ')).toBeNull();
    expect(settingError(ceiling, '0')).toBeNull();
    expect(settingError(ceiling, '40')).toBeNull();
    expect(settingError(ceiling, '-1')).toBeTruthy();
    expect(settingError(ceiling, 'lots')).toBeTruthy();
    // an ordinary number still needs a value
    expect(settingError(item({}), '')).toBeTruthy();
  });
  it('sends blank as null, and 0 as 0', () => {
    expect(toValue(ceiling, '')).toBeNull();
    expect(toValue(ceiling, '0')).toBe(0);
    expect(toValue(ceiling, '40')).toBe(40);
    expect(changedValues([ceiling], { markers_per_hour: '' })).toEqual({});
    expect(changedValues([ceiling], { markers_per_hour: '25' })).toEqual({ markers_per_hour: 25 });
    const set = item({ key: 'markers_per_hour', value: 25, nullable: true, min: 0 });
    expect(changedValues([set], { markers_per_hour: '' })).toEqual({ markers_per_hour: null });
  });
  it('says automatic for a blank', () => {
    expect(showValue(null, true)).toBe('automatic');
    expect(showValue(null)).toBe('not set');
    expect(showValue(0, true)).toBe('0');
  });
});

describe('settings form', () => {
  it('checks a setting against its bounds', () => {
    expect(settingError(item({}), '9')).toMatch(/at most 8/);
    expect(settingError(item({}), '3')).toBeNull();
    expect(settingError(item({ key: 'public_url', type: 'string' }), 'nope')).toBeTruthy();
  });
  it('types values for the server and only sends changes', () => {
    expect(toValue(item({}), '5')).toBe(5);
    expect(toValue(item({ type: 'bool' }), true)).toBe(true);
    expect(toValue(item({ type: 'string' }), '  hi ')).toBe('hi');
    const items = [item({ key: 'a', value: 4 }), item({ key: 'b', value: 4 }), item({ key: 'c', type: 'bool', value: false })];
    expect(changedValues(items, { a: '4', b: '6', c: true })).toEqual({ b: 6, c: true });
  });
});
