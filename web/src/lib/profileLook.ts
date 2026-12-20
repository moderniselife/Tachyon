import type { Profile } from '../api/types';

/** The colours and icons a profile can pick: the same fixed sets the server accepts (crates/api/src/parental.rs). */
export const PROFILE_COLORS = ['#7C9CFF', '#5EEAD4', '#F0B35A', '#F472B6', '#A78BFA', '#F87171', '#4ADE80', '#38BDF8'];
export const PROFILE_ICONS: { icon: string; label: string }[] = [
  { icon: '\u{1F98A}', label: 'Fox' },
  { icon: '\u{1F43C}', label: 'Panda' },
  { icon: '\u{1F680}', label: 'Rocket' },
  { icon: '\u{1F319}', label: 'Moon' },
  { icon: '\u{1F525}', label: 'Fire' },
  { icon: '\u{1F33F}', label: 'Herb' },
  { icon: '⭐', label: 'Star' },
  { icon: '\u{1F3A7}', label: 'Headphones' },
];

/** What goes in the circle: the picked icon, else the first letter of the name. */
export function profileMark(p: { name?: string | null; icon?: string | null } | null | undefined, fallback = '?'): string {
  if (p?.icon) return p.icon;
  return (p?.name ?? fallback).slice(0, 1).toUpperCase();
}

export type ProfileLook = Pick<Profile, 'color' | 'icon'>;
