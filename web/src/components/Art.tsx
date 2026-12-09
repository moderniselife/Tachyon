import { useState, type CSSProperties, type ReactNode } from 'react';
import type { Art as ArtT } from '../api/types';
import { mediaUrl } from '../api/client';

interface Props {
  art: ArtT;
  /** which image to use */
  variant: 'poster' | 'backdrop' | 'thumb';
  title?: string;
  /** show the title as text on the stand-in when there is no image */
  showTitle?: boolean;
  className?: string;
  titleClassName?: string;
  width?: number;
  children?: ReactNode;
  style?: CSSProperties;
}

/** Paints art.bg immediately, fades the image in over it, and falls back to the coloured stand-in. */
export function Art({ art, variant, title, showTitle = true, className = '', titleClassName = '', width, children, style }: Props) {
  const own = art[variant] ?? (variant === 'thumb' ? art.backdrop : null);
  // A wide card with no wide art crops the poster rather than showing an empty tile.
  const fill = !own && variant !== 'poster' ? art.poster : null;
  const src = mediaUrl(own ?? fill, width);
  const [state, setState] = useState<{ src: string | null; status: 'loading' | 'ok' | 'error' }>({ src, status: 'loading' });
  // Reset when the source changes (cards are reused across pages).
  const status = state.src === src ? state.status : 'loading';
  const hasImage = !!src && status !== 'error';
  const vars = { '--art-bg': art.bg, '--art-ink': art.ink, ...style } as CSSProperties;
  return (
    <div className={`art ${className}`} style={vars}>
      {src && status !== 'error' && (
        <img
          src={src}
          alt=""
          loading="lazy"
          decoding="async"
          className={`${status === 'ok' ? 'is-loaded' : ''}${fill ? ' is-fill' : ''}`}
          onLoad={() => setState({ src, status: 'ok' })}
          onError={() => setState({ src, status: 'error' })}
        />
      )}
      {showTitle && title && <span className={`art-title ${titleClassName} ${hasImage && status === 'ok' ? 'is-hidden' : ''}`}>{title}</span>}
      {children}
    </div>
  );
}
