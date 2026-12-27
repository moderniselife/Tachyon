import { describe, expect, it } from 'vitest';
import { backlogLine, fmtEta, last24hLine, paceLine } from './Tasks';
import type { TaskBacklog, TaskPace } from '../types';

const pace = (over: Partial<TaskPace>): TaskPace => ({ mode: 'automatic', ceilingPerHour: null, state: 'running', limit: null, message: 'Running', perHour: null, ...over });

describe('pace line', () => {
  it('says what holds a job back and how fast it goes', () => {
    expect(paceLine(pace({ state: 'waiting', limit: 'viewers', message: 'Waiting: someone is watching', perHour: 41.4 }))).toBe('Waiting: someone is watching · about 41 an hour');
    expect(paceLine(pace({ state: 'waiting', limit: 'requests', message: 'Limited by Real-Debrid requests', perHour: 12 }))).toBe('Limited by Real-Debrid requests · about 12 an hour');
    expect(paceLine(pace({ state: 'waiting', limit: 'cpu', message: 'Limited by CPU', perHour: 0 }))).toBe('Limited by CPU · about 0 an hour');
  });
  it('shows a ceiling, and nothing about a rate for a job that is off', () => {
    expect(paceLine(pace({ mode: 'ceiling', ceilingPerHour: 30, perHour: 28 }))).toBe('Running · about 28 an hour (ceiling 30 an hour)');
    expect(paceLine(pace({ mode: 'off', state: 'off', message: 'Off in Settings', perHour: 0 }))).toBe('Off in Settings');
    expect(paceLine(pace({ perHour: null }))).toBe('Running');
  });
});

const backlog = (over: Partial<TaskBacklog>): TaskBacklog => ({ waiting: 0, episodes: null, films: null, etaSecs: null, countedAt: null, ...over });

describe('backlog line', () => {
  it('says how much waits and for how long', () => {
    expect(backlogLine(backlog({ waiting: 2300, episodes: 2300, films: 0, etaSecs: 2 * 86400 }))).toBe('2,300 episodes waiting, about 2 days at the current pace');
    expect(backlogLine(backlog({ waiting: 2340, episodes: 2300, films: 40, etaSecs: 5 * 86400 }))).toBe('2,300 episodes and 40 films waiting, about 5 days at the current pace');
    expect(backlogLine(backlog({ waiting: 1, episodes: 0, films: 1, etaSecs: 600 }))).toBe('1 film waiting, less than an hour at the current pace');
    expect(backlogLine(backlog({ waiting: 12, etaSecs: 4 * 3600 }))).toBe('12 files waiting, about 4 hours at the current pace');
  });
  it('has no estimate when nothing is getting done, and says when nothing waits', () => {
    expect(backlogLine(backlog({ waiting: 300, etaSecs: null }))).toBe('300 files waiting, no estimate while it is not running');
    expect(backlogLine(backlog({ waiting: 0, etaSecs: 0 }))).toBe('Nothing waiting');
  });
  it('puts a wait in words', () => {
    expect(fmtEta(3599)).toBe('less than an hour');
    expect(fmtEta(3600)).toBe('about 1 hour');
    expect(fmtEta(30 * 3600)).toBe('about 30 hours');
    expect(fmtEta(3 * 86400)).toBe('about 3 days');
    expect(fmtEta(90 * 86400)).toBe('about 3 months');
    expect(fmtEta(900 * 86400)).toBe('more than 2 years');
  });
});

describe('last 24 hours line', () => {
  it('says how many preview sets were made and how many jobs were stopped', () => {
    expect(last24hLine('trickplay', { made: 3, stopped: 17 })).toBe('3 preview sets made in the last 24 hours, 17 jobs stopped to give way');
    expect(last24hLine('trickplay', { made: 1, stopped: 1 })).toBe('1 preview set made in the last 24 hours, 1 job stopped to give way');
    expect(last24hLine('trickplay', { made: 0, stopped: 0 })).toBe('0 preview sets made in the last 24 hours, 0 jobs stopped to give way');
    expect(last24hLine('markers', { made: 12, stopped: 0 })).toBe('12 items made in the last 24 hours, 0 jobs stopped to give way');
  });
});
