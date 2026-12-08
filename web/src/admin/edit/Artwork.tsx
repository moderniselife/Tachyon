import { useRef, useState } from 'react';
import { ApiError, mediaUrl } from '../../api/client';
import { FIELD_LABELS, useChooseArtwork, useImages, useSaveEdit, useUploadArtwork, type ArtSlot, type EditView, type ImageChoice } from '../edit';
import { Modal } from '../ui';

const SLOTS: ArtSlot[] = ['poster', 'backdrop', 'logo'];

/** Choose artwork: pick one of TMDB's images, or upload your own. Either way the slot is locked. */
export function ArtworkDialog({ view, onClose }: { view: EditView; onClose: () => void }) {
  const slots = view.kind === 'movie' || view.kind === 'show' ? SLOTS : (['poster'] as ArtSlot[]);
  const [slot, setSlot] = useState<ArtSlot>('poster');
  const canTmdb = view.kind === 'movie' || view.kind === 'show';
  const images = useImages(view.id, canTmdb && view.tmdbConfigured && view.tmdbId != null);
  const choose = useChooseArtwork(view.id);
  const upload = useUploadArtwork(view.id);
  const remove = useSaveEdit(view.id);
  const file = useRef<HTMLInputElement>(null);
  const current = view[slot];
  const choices: ImageChoice[] = images.data ? (slot === 'poster' ? images.data.posters : slot === 'backdrop' ? images.data.backdrops : images.data.logos) : [];
  const busy = choose.isPending || upload.isPending || remove.isPending;

  let note: string | null = null;
  if (canTmdb) {
    if (!view.tmdbConfigured) note = 'TMDB is not set up on this server, so its images cannot be offered. You can still upload your own.';
    else if (view.tmdbId == null) note = 'This title is not matched to TMDB yet. Fix the match to see its images, or upload your own.';
    else if (images.error) note = images.error instanceof ApiError ? images.error.message : 'Could not load TMDB images.';
  }

  return (
    <Modal title={`Choose artwork: ${view.title}`} onClose={onClose} wide footer={<button type="button" className="btn focusable" onClick={onClose}>Done</button>}>
      {slots.length > 1 && (
        <div className="rv-tabs" role="tablist" aria-label="Artwork type">
          {slots.map((s) => (
            <button key={s} type="button" role="tab" aria-selected={slot === s} className={`rv-tab focusable ${slot === s ? 'is-on' : ''}`} onClick={() => setSlot(s)}>{FIELD_LABELS[s]}</button>
          ))}
        </div>
      )}
      <div className="ed-art-current">
        {current ? <img className={`ed-art-img ed-art-${slot}`} src={mediaUrl(current, 400) ?? ''} alt={`Current ${FIELD_LABELS[slot].toLowerCase()}`} /> : <span className="ad-muted">No {FIELD_LABELS[slot].toLowerCase()} yet.</span>}
        <div className="ed-art-actions">
          <input ref={file} type="file" accept="image/jpeg,image/png,image/webp,image/gif" hidden onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) upload.mutate({ slot, file: f });
            e.target.value = '';
          }} />
          <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => file.current?.click()}>{upload.isPending ? 'Uploading...' : 'Upload an image'}</button>
          {current && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => remove.mutate({ [slot]: null })}>Remove</button>}
        </div>
      </div>
      {note && <p className="ad-hint ed-note" role="status">{note}</p>}
      {images.isFetching && !images.data && <p className="ad-hint" role="status">Loading TMDB images...</p>}
      {choices.length > 0 && (
        <ul className={`ed-images ed-images-${slot}`} aria-label={`TMDB ${FIELD_LABELS[slot].toLowerCase()} choices`}>
          {choices.map((c) => (
            <li key={c.path}>
              <button type="button" className="ed-image focusable" disabled={busy} onClick={() => choose.mutate({ slot, tmdbPath: c.path })} aria-label={`Use this ${FIELD_LABELS[slot].toLowerCase()}, ${c.width} pixels wide`}>
                <img src={mediaUrl(c.thumb) ?? ''} alt="" loading="lazy" />
              </button>
            </li>
          ))}
        </ul>
      )}
      {images.data && choices.length === 0 && <p className="ad-hint ed-note">TMDB has no {FIELD_LABELS[slot].toLowerCase()} images for this title.</p>}
    </Modal>
  );
}
