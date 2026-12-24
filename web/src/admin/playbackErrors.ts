// Pure logic of the Playback errors page: how a group is described.
import type { PlaybackErrorGroup } from './types';

/** "3 channels" / "1 title" / "2 titles and channels": where an error happened. */
export function whereLine(g: Pick<PlaybackErrorGroup, 'kinds' | 'subjectCount'>): string {
  const n = g.subjectCount;
  const only = g.kinds.filter((k) => k !== 'health');
  const noun = only.length === 1 ? (only[0] === 'channel' ? ['channel', 'channels'] : ['title', 'titles']) : only.length === 0 ? ['check', 'checks'] : ['title or channel', 'titles and channels'];
  return `${n} ${n === 1 ? noun[0] : noun[1]}`;
}

/** The names to show under a group: the first few, then how many more. */
export function namesLine(g: Pick<PlaybackErrorGroup, 'subjects' | 'subjectCount'>): string {
  const names = g.subjects.map((s) => s.name).filter(Boolean);
  const more = g.subjectCount - g.subjects.length;
  return names.join(', ') + (more > 0 ? ` and ${more} more` : '');
}

/** The sentence above the table. */
export function summaryLine(totals: { bug: number; source: number }, groups: PlaybackErrorGroup[], days: number): string {
  const when = days === 1 ? 'in the last day' : `in the last ${days} days`;
  if (!totals.bug && !totals.source) return `No playback errors ${when}.`;
  const bugGroups = groups.filter((g) => g.class === 'bug').length;
  const bugs = totals.bug ? `${bugGroups} ${bugGroups === 1 ? 'kind' : 'kinds'} of Tachyon bug (${totals.bug} ${totals.bug === 1 ? 'time' : 'times'})` : 'no Tachyon bugs';
  const src = totals.source ? `${totals.source} ${totals.source === 1 ? 'failure' : 'failures'} at the source` : 'nothing wrong at the source';
  return `${bugs}, ${src} ${when}.`;
}
