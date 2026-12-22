import { describe, expect, it } from 'vitest';
import { paceLine } from './Tasks';
import type { TaskPace } from '../types';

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
