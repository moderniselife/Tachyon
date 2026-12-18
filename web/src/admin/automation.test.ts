import { describe, expect, it } from 'vitest';
import { baseUrl, curlExample, haAutomationYaml, haSensorYaml } from './automation';

describe('automation examples', () => {
  it('trim the trailing slash off the server address', () => {
    expect(baseUrl('https://tv.example.org/')).toBe('https://tv.example.org');
    expect(baseUrl('https://tv.example.org')).toBe('https://tv.example.org');
  });

  it('put the token and the address into the curl example', () => {
    const c = curlExample('https://tv.example.org/', 'tat_abc');
    expect(c).toContain('Authorization: Bearer tat_abc');
    expect(c).toContain('https://tv.example.org/api/v1/automation/now-playing');
  });

  it('give Home Assistant a sensor and a binary sensor the automation can watch', () => {
    const y = haSensorYaml('https://tv.example.org', 'tat_abc');
    expect(y).toContain('Bearer tat_abc');
    expect(y).toContain('value_json.playing');
    expect(y).toContain('binary_sensor:');
    expect(haAutomationYaml()).toContain('binary_sensor.tachyon_playing');
  });
});
