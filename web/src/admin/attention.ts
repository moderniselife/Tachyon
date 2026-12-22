import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import { useMyRequests } from '../api/requests';
import { ak, useCanary } from './api';
import { describe, useSearchHealth } from './SearchBanner';
import { useProposals } from './ai';
import { useReviewMatches } from './edit';
import type { LanguageList } from './languages';
import type { BadgeKey } from './nav';
import type { Dashboard } from './types';

export interface NavBadge {
  count: number;
  /** A red dot: something is broken, not just waiting. */
  bad?: boolean;
  /** What a screen reader says. */
  text: string;
}
export type NavBadges = Partial<Record<BadgeKey, NavBadge>>;

const SLOW = 30_000;

const some = (n: number | undefined, one: string, many: string): NavBadge | undefined => (n ? { count: n, text: `${n} ${n === 1 ? one : many}` } : undefined);

/** Turns what the server says into the counts and dots beside page names. Unknown stays unmarked. */
export function navBadges(d: { playing?: number; down?: number; review?: number; languages?: number; requests?: number; healthFailed?: boolean; searchBroken?: boolean }): NavBadges {
  const out: NavBadges = {
    playing: some(d.playing, 'stream', 'streams'),
    review: some(d.review, 'to look at', 'to look at'),
    languages: some(d.languages, 'to review', 'to review'),
    requests: d.searchBroken
      ? { count: d.requests ?? 0, bad: true, text: `${d.requests ? `${d.requests} waiting for approval, ` : ''}searching is broken` }
      : some(d.requests, 'waiting for approval', 'waiting for approval'),
    sources: d.down ? { count: 0, bad: true, text: `${d.down} ${d.down === 1 ? 'source is' : 'sources are'} down` } : undefined,
    health: d.healthFailed ? { count: 0, bad: true, text: 'the latest check failed' } : undefined,
  };
  return Object.fromEntries(Object.entries(out).filter(([, v]) => v)) as NavBadges;
}

/** Everything the admin might have to deal with. Checked every 30 seconds, whatever page is open. */
export function useAttention() {
  // Shares the dashboard's cache: on that page its own faster refresh keeps this current too.
  const dash = useQuery({ queryKey: ak.dashboard, queryFn: ({ signal }: { signal: AbortSignal }) => api.get<Dashboard>('/admin/dashboard', undefined, signal), refetchInterval: SLOW, staleTime: 2000 });
  const langs = useQuery({ queryKey: ['admin', 'languages', 'list'], queryFn: ({ signal }) => api.get<LanguageList>('/admin/languages', undefined, signal), refetchInterval: SLOW, staleTime: 5000 });
  const requests = useMyRequests('all', undefined, SLOW);
  const proposals = useProposals('pending', SLOW);
  const matches = useReviewMatches(0, 50, SLOW);
  const canary = useCanary(1);
  const search = useSearchHealth();
  const waiting = requests.data?.items.filter((r) => r.status === 'pending' && r.backend === 'native') ?? [];
  const latest = canary.data?.latest ?? null;
  return {
    waiting,
    proposals: proposals.data?.counts.pending ?? 0,
    matches: matches.data?.total ?? 0,
    languages: langs.data?.counts.review ?? 0,
    /** Set only when nothing can be found, not when a few indexers fail. */
    searchBroken: describe(search.data, false),
    failedCheck: latest && !latest.ok ? latest : null,
    playing: dash.data?.nowPlaying.length,
    down: dash.data?.sources.filter((s) => s.health === 'down').length,
  };
}

export type Attention = ReturnType<typeof useAttention>;

export const badgesFrom = (a: Attention): NavBadges =>
  navBadges({ playing: a.playing, down: a.down, review: a.proposals + a.matches, languages: a.languages, requests: a.waiting.length, healthFailed: !!a.failedCheck, searchBroken: !!a.searchBroken });
