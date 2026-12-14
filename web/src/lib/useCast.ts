import { useCallback, useEffect, useState, useSyncExternalStore, type RefObject } from 'react';
import { deviceSupportsUhd, getCastState, initCast, subscribeCast, type RemoteState } from './cast';
import { useSettings } from './settings';
import { api } from '../api/client';

export interface CastHook extends RemoteState {
  /** Show the cast button: the SDK is loaded and a device is around (or we are connected). */
  showButton: boolean;
  uhd: boolean;
}

/** Cast state for the UI. Loads the SDK on first use, only where casting is allowed. */
export function useCast(): CastHook {
  const { castEnabled } = useSettings();
  useEffect(() => {
    if (castEnabled) {
      void initCast({
        enabled: true,
        mock: import.meta.env.VITE_MOCK === '1',
        // Tachyon's own receiver, when the admin registered one
        appId: () => api.get<{ castAppId?: string }>('/status').then((s) => s.castAppId),
      });
    }
  }, [castEnabled]);
  const s = useSyncExternalStore(subscribeCast, getCastState, getCastState);
  return { ...s, showButton: castEnabled && (s.available || s.connected), uhd: deviceSupportsUhd(s.model) };
}

type AirPlayEl = HTMLMediaElement & { webkitShowPlaybackTargetPicker?: () => void };

export function airPlaySupported(): boolean {
  return typeof window !== 'undefined' && 'WebKitPlaybackTargetAvailabilityEvent' in window;
}

/** Safari AirPlay: a button appears when a target is around. `dep` re-binds when the element is replaced. */
export function useAirPlay(ref: RefObject<HTMLMediaElement | null>, dep: unknown): { available: boolean; wireless: boolean; show: () => void } {
  const { castEnabled } = useSettings();
  const [available, setAvailable] = useState(false);
  const [wireless, setWireless] = useState(false);
  useEffect(() => {
    const el = ref.current as AirPlayEl | null;
    if (!el || !castEnabled || !airPlaySupported()) return;
    const onAvail = (e: Event) => setAvailable((e as Event & { availability?: string }).availability === 'available');
    const onWireless = () => setWireless(!!(el as HTMLMediaElement & { webkitCurrentPlaybackTargetIsWireless?: boolean }).webkitCurrentPlaybackTargetIsWireless);
    el.addEventListener('webkitplaybacktargetavailabilitychanged', onAvail);
    el.addEventListener('webkitcurrentplaybacktargetiswirelesschanged', onWireless);
    return () => {
      el.removeEventListener('webkitplaybacktargetavailabilitychanged', onAvail);
      el.removeEventListener('webkitcurrentplaybacktargetiswirelesschanged', onWireless);
    };
  }, [ref, dep, castEnabled]);
  const show = useCallback(() => (ref.current as AirPlayEl | null)?.webkitShowPlaybackTargetPicker?.(), [ref]);
  return { available: available && castEnabled, wireless, show };
}
