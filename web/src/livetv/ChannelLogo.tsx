import { useState } from 'react';
import { mediaUrl } from '../api/client';

/** A channel's logo through the server (tuner addresses are often LAN-only), or `fallback` when
 *  there is none or it fails to load. */
export function ChannelLogo({ channel, className, fallback = null }: { channel: { id: string; logo: string | null }; className?: string; fallback?: React.ReactNode }) {
  const [failed, setFailed] = useState(false);
  if (!channel.logo || failed) return <>{fallback}</>;
  // stored art (an imported channel's logo) comes at a logo's size, not the original upload
  const src = /^https?:/.test(channel.logo) ? mediaUrl(`/api/v1/livetv/channels/${channel.id}/logo`) : mediaUrl(channel.logo, 320);
  return <img src={src ?? ''} alt="" loading="lazy" className={className} onError={() => setFailed(true)} />;
}
