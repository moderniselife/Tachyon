import type { ChartItem } from '../api/charts';

/** Where a title that isn't in the library stands for this person, and what the sheet offers. */
export interface ChartRequestState {
  /** `mine`: this account asked; `others`: someone else did; `none`: nobody yet. */
  requested: 'mine' | 'others' | 'none';
  /** On this profile's list: they're told when it arrives. */
  onList: boolean;
  /** The main button's words. */
  primary: string;
  /** The main button does nothing more. */
  primaryDone: boolean;
  /** The line under the title. */
  status: string;
}

/**
 * `created`: what the Request button just got back (`watching` when someone else had already
 * asked, so it went on the list instead); `listed`: what the list button just did, if anything.
 */
export function chartRequestState(item: ChartItem, created?: string, listed?: boolean): ChartRequestState {
  const requested: ChartRequestState['requested'] =
    item.requested === 'mine' || (created && created !== 'watching') ? 'mine' : item.requested === 'others' || created === 'watching' ? 'others' : 'none';
  const onList = listed ?? (!!item.wanted || created === 'watching');
  if (requested === 'mine') return { requested, onList, primary: 'Requested', primaryDone: true, status: 'Requested: you’ll be told when it’s ready' };
  if (requested === 'others')
    return onList
      ? { requested, onList, primary: 'Requested · You’ll be told', primaryDone: true, status: 'Requested by someone else: you’ll be told when it’s ready' }
      : { requested, onList, primary: 'Requested · Notify me', primaryDone: false, status: 'Requested by someone else' };
  return { requested, onList, primary: item.mediaType === 'tv' ? 'Request…' : 'Request', primaryDone: false, status: onList ? 'On your list: you’ll be told when it’s here' : 'Not in your library yet' };
}

/** The little badge on a chart poster that isn't in the library. */
export function chartBadge(item: ChartItem): string {
  if (item.requested) return 'Requested';
  if (item.wanted) return 'On your list';
  return 'Not here yet';
}
