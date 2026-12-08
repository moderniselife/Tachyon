import { useEffect, useRef } from 'react';
import { IconClose } from './Icons';

/** The privacy-friendly embed URL for a YouTube video id. */
export function trailerEmbedUrl(key: string): string {
  return `https://www.youtube-nocookie.com/embed/${encodeURIComponent(key)}?autoplay=1&rel=0`;
}

/** Plays a YouTube trailer in a modal; Escape or a click outside closes it. */
export function TrailerModal({ keyId, title, onClose }: { keyId: string; title: string; onClose: () => void }) {
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      previous?.focus();
    };
  }, [onClose]);
  return (
    <div className="trailer-scrim" role="presentation" onClick={onClose}>
      <div className="trailer-modal" role="dialog" aria-modal="true" aria-label={`Trailer: ${title}`} onClick={(e) => e.stopPropagation()}>
        <button ref={closeRef} type="button" className="btn btn-icon trailer-close focusable" aria-label="Close trailer" onClick={onClose}><IconClose size={20} /></button>
        <iframe
          className="trailer-frame"
          src={trailerEmbedUrl(keyId)}
          title={`${title} trailer`}
          allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
          allowFullScreen
          referrerPolicy="strict-origin-when-cross-origin"
        />
      </div>
    </div>
  );
}
