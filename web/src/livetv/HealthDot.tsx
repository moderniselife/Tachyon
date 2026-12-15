import { healthColour, healthText, type ChannelHealth } from '../lib/channelHealth';

/** A dot in the channel's health colour (nothing until it has been tried). */
export function HealthDot({ health }: { health?: ChannelHealth | null }) {
  if (!health || health.samples < 1) return null;
  const text = healthText(health);
  return <i className="health-dot" style={{ background: healthColour(health.score) }} title={text} role="img" aria-label={text} />;
}
