import { describe, expect, it } from 'vitest';
import { canVote, choiceText, updateLine, type UpdateNotice } from './updateVote';

const choices = [
  { id: 'now', label: 'Now', at: 1_800_000_000, votes: 0 },
  { id: 'night', label: 'Tonight at 3 am', at: 1_800_000_000 + 4 * 3600, votes: 2 },
  { id: 'tomorrow', label: 'Tomorrow', at: 1_800_000_000 + 24 * 3600, votes: 0 },
];
const voting: UpdateNotice = { state: 'voting', closesAt: 1_800_000_000 + 3000, installAt: null, summary: [], choices, decided: null };

describe('update vote text', () => {
  it('shows plain labels, and the local clock for tonight and tomorrow', () => {
    expect(choiceText(choices[0]!, 'en-US')).toBe('Now');
    const t = new Date((1_800_000_000 + 4 * 3600) * 1000).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' });
    expect(choiceText(choices[1]!, 'en-US')).toBe(`Tonight · ${t}`);
    expect(choiceText(choices[2]!, 'en-US')).toMatch(/^Tomorrow · \d{1,2}:\d{2}/);
  });
  it('counts the minutes until the vote closes', () => {
    expect(updateLine(voting, 1_800_000_000, 'en-US')).toContain('closes in 50 min');
    expect(updateLine(voting, 1_800_000_000 + 2990, 'en-US')).toContain('closes in 1 min');
  });
  it('says when an urgent fix goes in', () => {
    const u: UpdateNotice = { ...voting, state: 'urgent', installAt: 1_800_000_300 };
    expect(updateLine(u, 1_800_000_000)).toContain('in 5 minutes');
    expect(updateLine(u, 1_800_000_270)).toContain('in 30 s');
  });
  it('only offers a vote while it is open', () => {
    expect(canVote(voting, 1_800_000_000)).toBe(true);
    expect(canVote(voting, 1_800_003_001)).toBe(false);
    expect(canVote({ ...voting, state: 'decided' }, 1_800_000_000)).toBe(false);
    expect(canVote(null, 1_800_000_000)).toBe(false);
  });
});
