import { createContext, useContext } from 'react';

/** What the player is playing, and how it was opened (the route's query string and navigation state). */
export interface PlayTarget {
  id: string;
  /** The query string, with its leading "?" (or empty): `queue`, `file`. */
  search: string;
  state: unknown;
}

export interface PlayDock {
  target: PlayTarget;
  /** The player is a small floating window over the page the viewer is browsing. */
  mini: boolean;
  /** Shrink to the floating window (the caller then leaves the player page). */
  minimize: () => void;
  /** Back to the full player. */
  expand: () => void;
  /** Stop and remove the player. */
  close: () => void;
  /** Start another title in the same player (next episode): replaces the page when full, the target when small. */
  replace: (id: string, search: string, state: unknown) => void;
  /** Change the query string (another version of the title) without a new history entry. */
  updateSearch: (fn: (p: URLSearchParams) => URLSearchParams | void) => void;
}

export const PlayDockCtx = createContext<PlayDock | null>(null);

export function usePlayDock(): PlayDock {
  const v = useContext(PlayDockCtx);
  if (!v) throw new Error('usePlayDock outside PlayerHost');
  return v;
}

export interface Pos { x: number; y: number }

/** Keep a window of w by h fully on screen, with a small margin. */
export function clampPos(p: Pos, w: number, h: number, vw: number, vh: number, margin = 8): Pos {
  const maxX = Math.max(margin, vw - w - margin);
  const maxY = Math.max(margin, vh - h - margin);
  return { x: Math.min(maxX, Math.max(margin, p.x)), y: Math.min(maxY, Math.max(margin, p.y)) };
}
