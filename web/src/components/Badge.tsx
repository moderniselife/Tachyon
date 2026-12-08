import type { Badge as BadgeT } from '../api/types';
import { badgeLabel } from '../lib/format';

export function Badge({ badge, className = '', upper = false }: { badge: BadgeT; className?: string; upper?: boolean }) {
  const label = badgeLabel(badge);
  if (!badge || !label) return null;
  return <span className={`badge badge-${badge} ${className}`}>{upper ? label.toUpperCase() : label}</span>;
}
