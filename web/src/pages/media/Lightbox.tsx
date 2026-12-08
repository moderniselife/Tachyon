import { useEffect, useRef, useState } from 'react';
import { mediaUrl } from '../../api/client';
import { usePhoto } from '../../api/media';
import type { PhotoCard, PhotoDetail } from '../../api/types';
import { IconChevronLeft, IconChevronRight, IconClose, IconInfo } from '../../components/Icons';
import { fmtBytes } from '../../lib/format';

const largeUrl = (p: PhotoCard) => mediaUrl(`/api/v1/photos/${p.id}/image?w=1920`);

/** "1/250 s", "f/2.8", "35 mm" ... only the fields that exist. */
export function exifRows(d: PhotoDetail): [string, string][] {
  const rows: [string, string | null][] = [
    ['Taken', new Date(d.takenAt).toLocaleString('en-US', { dateStyle: 'medium', timeStyle: d.takenExif ? 'short' : undefined }) + (d.takenExif ? '' : ' (file date)')],
    ['Camera', [d.cameraMake, d.cameraModel].filter(Boolean).join(' ') || null],
    ['Lens', d.lens],
    ['Exposure', d.exposure ? `${d.exposure} s` : null],
    ['Aperture', d.fNumber ? `f/${d.fNumber}` : null],
    ['ISO', d.iso ? String(d.iso) : null],
    ['Focal length', d.focalLength ? `${Math.round(d.focalLength * 10) / 10} mm` : null],
    ['Size', d.width && d.height ? `${d.width} × ${d.height}` : null],
    ['File', fmtBytes(d.sizeBytes)],
    ['Folder', d.folder || null],
  ];
  return rows.filter((r): r is [string, string] => r[1] != null && r[1] !== '');
}

interface Props {
  photos: PhotoCard[];
  index: number;
  onIndex: (i: number) => void;
  onClose: () => void;
  /** Called when the last photos are in view so the list can load more. */
  onNearEnd?: () => void;
}

export function Lightbox({ photos, index, onIndex, onClose, onNearEnd }: Props) {
  const [info, setInfo] = useState(false);
  const photo = photos[index];
  const detail = usePhoto(info && photo ? photo.id : null);
  const root = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(null);

  useEffect(() => {
    opener.current = document.activeElement;
    root.current?.focus();
    const prevOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      document.body.style.overflow = prevOverflow;
      if (opener.current instanceof HTMLElement) opener.current.focus();
    };
  }, []);

  const go = (to: number) => {
    if (to >= 0 && to < photos.length) onIndex(to);
  };
  useEffect(() => {
    if (index >= photos.length - 4) onNearEnd?.();
    // warm the neighbours so arrow keys feel instant
    for (const n of [photos[index + 1], photos[index - 1]]) {
      if (!n) continue;
      const u = largeUrl(n);
      if (u) new Image().src = u;
    }
  }, [index, photos, onNearEnd]);

  const onKey = (e: React.KeyboardEvent) => {
    switch (e.key) {
      case 'ArrowRight': go(index + 1); break;
      case 'ArrowLeft': go(index - 1); break;
      case 'Home': go(0); break;
      case 'End': go(photos.length - 1); break;
      case 'Escape': onClose(); break;
      case 'i': case 'I': setInfo((v) => !v); break;
      default: return;
    }
    e.preventDefault();
    e.stopPropagation();
  };

  if (!photo) return null;
  const src = largeUrl(photo);
  return (
    <div ref={root} className="lightbox" role="dialog" aria-modal="true" aria-label={`Photo ${index + 1} of ${photos.length}: ${photo.name}`} tabIndex={-1} onKeyDown={onKey}>
      <div className="lb-stage">
        <div className="lb-top">
          <span className="lb-name">{photo.name}</span>
          <button type="button" className="mp-btn focusable" aria-label="Photo info" aria-pressed={info} onClick={() => setInfo((v) => !v)}><IconInfo size={20} /></button>
          <button type="button" className="mp-btn focusable" aria-label="Close" onClick={onClose}><IconClose size={20} /></button>
        </div>
        <button type="button" className="lb-nav lb-prev focusable" aria-label="Previous photo" disabled={index === 0} onClick={() => go(index - 1)}><IconChevronLeft size={22} /></button>
        {src && <img key={photo.id} src={src} alt={photo.name} />}
        <button type="button" className="lb-nav lb-next focusable" aria-label="Next photo" disabled={index === photos.length - 1} onClick={() => go(index + 1)}><IconChevronRight size={22} /></button>
        <span className="lb-count" aria-hidden="true">{index + 1} / {photos.length}</span>
      </div>
      {info && (
        <aside className="exif" aria-label="Photo details">
          <h2>Details</h2>
          {detail.isLoading && <p className="set-note">Loading…</p>}
          {detail.data && (
            <>
              <dl>
                {exifRows(detail.data).map(([k, v]) => (<div key={k} style={{ display: 'contents' }}><dt>{k}</dt><dd>{v}</dd></div>))}
              </dl>
              {detail.data.gps && (
                <a href={`https://www.openstreetmap.org/?mlat=${detail.data.gps.latitude}&mlon=${detail.data.gps.longitude}#map=14/${detail.data.gps.latitude}/${detail.data.gps.longitude}`} target="_blank" rel="noreferrer noopener">
                  {detail.data.gps.latitude.toFixed(4)}, {detail.data.gps.longitude.toFixed(4)} on a map
                </a>
              )}
            </>
          )}
          {detail.isError && <p className="set-note">No details for this photo.</p>}
        </aside>
      )}
    </div>
  );
}
