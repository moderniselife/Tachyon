/** Helpers for the Automation page: the examples shown next to a new token. */

export interface AutomationToken {
  id: string;
  name: string;
  hint: string;
  createdAt: string;
  lastUsedAt: string | null;
}

/** What the server says when a token is made: the only time `token` is ever shown. */
export interface NewAutomationToken extends AutomationToken {
  token: string;
}

/** The server's own address without a trailing slash, for the examples. */
export function baseUrl(origin: string): string {
  return origin.replace(/\/+$/, '');
}

export function curlExample(origin: string, token: string): string {
  return `curl -H "Authorization: Bearer ${token}" ${baseUrl(origin)}/api/v1/automation/now-playing`;
}

/** A Home Assistant `rest` sensor that says whether anything is playing, and its title. */
export function haSensorYaml(origin: string, token: string): string {
  return [
    'rest:',
    `  - resource: ${baseUrl(origin)}/api/v1/automation/now-playing`,
    '    scan_interval: 10',
    '    headers:',
    `      Authorization: "Bearer ${token}"`,
    '    sensor:',
    '      - name: "Tachyon"',
    '        value_template: "{{ value_json.state }}"',
    '        json_attributes:',
    '          - sessions',
    '          - count',
    '    binary_sensor:',
    '      - name: "Tachyon playing"',
    '        value_template: "{{ value_json.playing }}"',
  ].join('\n');
}

/** An automation that dims the lights while something plays and brings them back after. */
export function haAutomationYaml(): string {
  return [
    'automation:',
    '  - alias: "Dim lights while Tachyon plays"',
    '    trigger:',
    '      - platform: state',
    '        entity_id: binary_sensor.tachyon_playing',
    '    action:',
    '      - choose:',
    '          - conditions: "{{ trigger.to_state.state == \'on\' }}"',
    '            sequence:',
    '              - service: light.turn_on',
    '                target: { entity_id: light.living_room }',
    '                data: { brightness_pct: 15 }',
    '        default:',
    '          - service: light.turn_on',
    '            target: { entity_id: light.living_room }',
    '            data: { brightness_pct: 100 }',
  ].join('\n');
}
