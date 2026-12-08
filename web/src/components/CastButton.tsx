import { endCastSession, requestCastSession } from '../lib/cast';
import { useAirPlay, useCast } from '../lib/useCast';
import { IconAirplay, IconCast } from './Icons';

/**
 * Chromecast (Chrome/Edge) and AirPlay (Safari) buttons. Renders nothing when neither has a
 * target, when casting is switched off in Settings, or in mock mode.
 */
export function CastButtons({ media, dep, className = 'pl-btn', size = 22 }: { media: React.RefObject<HTMLMediaElement | null>; dep?: unknown; className?: string; size?: number }) {
  const cast = useCast();
  const air = useAirPlay(media, dep);
  return (
    <>
      {cast.showButton && (
        <button
          type="button"
          className={`${className} focusable ${cast.connected ? 'is-casting' : ''}`}
          aria-label={cast.connected ? `Stop casting to ${cast.device ?? 'device'}` : 'Cast'}
          aria-pressed={cast.connected}
          title={cast.connected ? `Casting to ${cast.device ?? 'device'}. Click to stop.` : 'Cast to a device'}
          onClick={() => (cast.connected ? endCastSession() : void requestCastSession())}
        >
          <IconCast size={size} />
        </button>
      )}
      {air.available && (
        <button type="button" className={`${className} focusable ${air.wireless ? 'is-casting' : ''}`} aria-label="AirPlay" title="AirPlay" onClick={air.show}>
          <IconAirplay size={size} />
        </button>
      )}
    </>
  );
}
