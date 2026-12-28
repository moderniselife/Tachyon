import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { api } from './client';
import type { TitleCard } from './types';

// "Not sure what to watch?" (docs/api.md "What to watch"): a few questions, then a pick.

export type KindAnswer = 'movie' | 'show' | null;
export type TimeAnswer = 'quick' | 'evening' | 'weekend' | 'long' | null;
export type WhoAnswer = 'solo' | 'partner' | 'family';

export interface Answers {
  kind: KindAnswer;
  mood: string | null;
  time: TimeAnswer;
  who: WhoAnswer;
  /** "More like this" taps. */
  like: string[];
  /** "Not this" taps. */
  exclude: string[];
}

export const NO_ANSWERS: Answers = { kind: null, mood: null, time: null, who: 'solo', like: [], exclude: [] };

export interface WhatPick extends TitleCard {
  reason: string;
  detail?: string | null;
  overview?: string | null;
}

export interface WhatShelf {
  id: string;
  title: string;
  subtitle?: string | null;
  items: (TitleCard & { reason?: string | null })[];
}

export interface WhatToWatch {
  picks: WhatPick[];
  /** `time` and/or `mood`: set aside because nothing fit them. */
  loosened?: string[];
  shelves: WhatShelf[];
  personalised: boolean;
}

export const MOODS: { id: string; name: string }[] = [
  { id: 'cozy', name: 'Cozy' },
  { id: 'feel-good', name: 'Feel-good' },
  { id: 'laugh', name: 'Make me laugh' },
  { id: 'edge', name: 'Edge of my seat' },
  { id: 'mind-bending', name: 'Mind-bending' },
  { id: 'date-night', name: 'Date night' },
  { id: 'scary', name: 'Scary' },
  { id: 'adventure', name: 'Big adventure' },
];

export const WHO: { id: WhoAnswer; name: string }[] = [
  { id: 'solo', name: 'Just me' },
  { id: 'partner', name: 'Me and my partner' },
  { id: 'family', name: 'The family, with kids' },
];

export interface TimeOption {
  id: TimeAnswer;
  name: string;
  caption?: string;
}

/** How much time: what makes sense depends on film or show. */
export function timeOptions(kind: KindAnswer): TimeOption[] {
  const none: TimeOption = { id: null, name: 'No limit' };
  if (kind === 'movie') return [{ id: 'quick', name: 'Under 90 minutes' }, { id: 'evening', name: 'A full film' }, none];
  if (kind === 'show') {
    return [
      { id: 'quick', name: 'Short episodes', caption: 'Episodes under 30 minutes' },
      { id: 'weekend', name: 'Finish by Sunday' },
      { id: 'long', name: 'A long one to settle into' },
      none,
    ];
  }
  return [{ id: 'quick', name: 'Under 90 minutes' }, { id: 'weekend', name: 'Finish by Sunday' }, none];
}

/** The answers as the server's query (nothing for what wasn't answered). */
export function toParams(a: Answers): Record<string, string | undefined> {
  return {
    kind: a.kind ?? undefined,
    mood: a.mood ?? undefined,
    time: a.time ?? undefined,
    audience: a.who === 'solo' ? undefined : a.who,
    like: a.like.length ? a.like.join(',') : undefined,
    exclude: a.exclude.length ? a.exclude.join(',') : undefined,
  };
}

/** The big pick and the posters under it, for "Something else" (`offset` wraps around the picks). */
export function window4(picks: WhatPick[], offset: number): { big: WhatPick | null; more: WhatPick[] } {
  if (picks.length === 0) return { big: null, more: [] };
  const at = ((offset % picks.length) + picks.length) % picks.length;
  const more: WhatPick[] = [];
  for (let i = 1; i < picks.length && more.length < 4; i++) more.push(picks[(at + i) % picks.length]);
  return { big: picks[at], more };
}

/** "Nothing fit that exactly, so I set aside the time." (nothing when nothing was set aside). */
export function loosenedLine(loosened: string[] | undefined): string | null {
  const names: Record<string, string> = { time: 'the time', mood: 'the mood' };
  const parts = (loosened ?? []).map((x) => names[x]).filter((x): x is string => !!x);
  return parts.length ? `Nothing fit that exactly, so I set aside ${parts.join(' and ')}.` : null;
}

export const useWhatToWatch = (a: Answers, enabled = true) =>
  useQuery({
    queryKey: ['what-to-watch', a],
    queryFn: ({ signal }) => api.get<WhatToWatch>('/what-to-watch', toParams(a), signal),
    enabled,
    staleTime: 30_000,
    placeholderData: keepPreviousData,
    retry: false,
  });
