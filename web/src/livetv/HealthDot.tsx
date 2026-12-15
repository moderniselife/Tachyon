import { healthColour, healthPosition, healthText, type ChannelHealth } from '../lib/channelHealth';

/**
 * A channel's health as a tiny bar from red (never starts) to green (always does), with a dot
 * where this channel sits. Easier to read than a colour alone, and the same width on every row
 * so a long list stays tidy. A channel not checked yet gets an empty grey bar.
 */
export function HealthDot({ health }: { health?: ChannelHealth | null }) {
  const checked = !!health && health.samples > 0;
  const text = checked ? healthText(health) : 'Not checked yet';
  return (
    <i className={checked ? 'health-bar' : 'health-bar unchecked'} title={text} role="img" aria-label={text}>
      {checked && <b style={{ left: `${Math.round(healthPosition(health.score) * 100)}%`, background: healthColour(health.score) }} />}
    </i>
  );
}
