import { useCallback, useEffect, useState, type RefObject } from 'react';
import { IconPip } from './Icons';

type PipVideo = HTMLVideoElement & {
  webkitSupportsPresentationMode?: (mode: string) => boolean;
  webkitSetPresentationMode?: (mode: string) => void;
  webkitPresentationMode?: string;
};

/** Into or out of Picture in Picture (the p key). */
export function togglePictureInPicture(video: HTMLVideoElement | null) {
  const v = video as PipVideo | null;
  if (!v) return;
  if (document.pictureInPictureElement) {
    void document.exitPictureInPicture().catch(() => undefined);
  } else if (document.pictureInPictureEnabled && v.requestPictureInPicture) {
    void v.requestPictureInPicture().catch(() => undefined);
  } else if (v.webkitSetPresentationMode) {
    v.webkitSetPresentationMode(v.webkitPresentationMode === 'picture-in-picture' ? 'inline' : 'picture-in-picture');
  }
}

/** Picture in Picture for a player's <video>: the standard API, or Safari's own on older iOS. */
export function usePictureInPicture(video: RefObject<HTMLVideoElement | null>, dep?: unknown) {
  const [supported, setSupported] = useState(false);
  const [active, setActive] = useState(false);
  useEffect(() => {
    const v = video.current as PipVideo | null;
    if (!v) return;
    setSupported(
      (typeof document !== 'undefined' && document.pictureInPictureEnabled && !v.disablePictureInPicture) ||
        !!v.webkitSupportsPresentationMode?.('picture-in-picture'),
    );
    const on = () => setActive(true);
    const off = () => setActive(false);
    const webkit = () => setActive(v.webkitPresentationMode === 'picture-in-picture');
    v.addEventListener('enterpictureinpicture', on);
    v.addEventListener('leavepictureinpicture', off);
    v.addEventListener('webkitpresentationmodechanged', webkit);
    return () => {
      v.removeEventListener('enterpictureinpicture', on);
      v.removeEventListener('leavepictureinpicture', off);
      v.removeEventListener('webkitpresentationmodechanged', webkit);
    };
  }, [video, dep]);
  const toggle = useCallback(() => togglePictureInPicture(video.current), [video]);
  return { supported, active, toggle };
}

/** The player's Picture in Picture button (nothing where the browser can't do it). */
export function PipButton({ video, dep }: { video: RefObject<HTMLVideoElement | null>; dep?: unknown }) {
  const pip = usePictureInPicture(video, dep);
  if (!pip.supported) return null;
  return (
    <button type="button" className="pl-btn focusable" aria-label={pip.active ? 'Exit Picture in Picture' : 'Picture in Picture'} aria-pressed={pip.active} title="Picture in Picture (p)" onClick={pip.toggle}>
      <IconPip size={22} />
    </button>
  );
}
