import { createContext, useContext, useEffect, useState, type ReactNode } from 'react';
import { getToken, mediaUrl } from '../api/client';
import { useHome } from '../api/hooks';

/** What the ambient backdrop shows: a backdrop image and its tint. */
export interface AmbientArt {
  image: string | null;
  tint: string | null;
}

const Ctx = createContext<(a: AmbientArt | null) => void>(() => {});

/** Pages call this with the art of what the viewer is looking at; null leaves the last art. */
export function useAmbient(image: string | null | undefined, tint?: string | null) {
  const set = useContext(Ctx);
  useEffect(() => {
    if (image || tint) set({ image: image ?? null, tint: tint ?? null });
  }, [image, tint, set]);
}

const KEY = 'tachyon.ambient';

/** The last art shown, so a reload on any page opens on it rather than on black. */
function saved(): AmbientArt | null {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? 'null') as AmbientArt | null;
    return v && (typeof v.image === 'string' || typeof v.tint === 'string') ? { image: v.image ?? null, tint: v.tint ?? null } : null;
  } catch {
    return null;
  }
}

function remember(art: AmbientArt) {
  try {
    const prev = saved();
    localStorage.setItem(KEY, JSON.stringify({ image: art.image ?? prev?.image ?? null, tint: art.tint ?? prev?.tint ?? null }));
  } catch {
    // storage full or blocked: the backdrop just starts dark next time
  }
}

/** The fixed, blurred art behind the whole interface (docs/design.md, "ambient backdrop"). Two
 *  layers crossfade so a change of subject melts rather than cuts. */
export function AmbientProvider({ children }: { children: ReactNode }) {
  const [layers, setLayers] = useState<{ a: string | null; b: string | null; front: 'a' | 'b' }>(() => {
    const art = saved();
    return { a: art?.image ? mediaUrl(art.image, 640) ?? null : null, b: null, front: 'a' };
  });
  const [tint, setTint] = useState<string | null>(() => saved()?.tint ?? null);
  const [set] = useState(() => (art: AmbientArt | null) => {
    if (!art) return;
    remember(art);
    if (art.tint) setTint(art.tint);
    const url = art.image ? mediaUrl(art.image, 640) : null;
    if (!url) return;
    setLayers((l) => {
      const cur = l.front === 'a' ? l.a : l.b;
      if (cur === url) return l;
      return l.front === 'a' ? { a: l.a, b: url, front: 'b' } : { a: url, b: l.b, front: 'a' };
    });
  });
  return (
    <Ctx.Provider value={set}>
      {!saved()?.image && getToken() && <AmbientSeed />}
      <div className="ambient" aria-hidden="true" style={tint ? ({ '--ambient': tint } as React.CSSProperties) : undefined}>
        <div className="ambient-tint" />
        {(['a', 'b'] as const).map((k) => (
          <div key={k} className={`ambient-layer ${layers.front === k && layers[k] ? 'is-on' : ''}`} style={layers[k] ? { backgroundImage: `url("${layers[k]}")` } : undefined} />
        ))}
      </div>
      {children}
    </Ctx.Provider>
  );
}

/** Nothing remembered yet (a new browser, or only tints so far): start from the home billboard,
 *  which is what was played most recently, so no page opens on plain black. */
function AmbientSeed() {
  const { data } = useHome();
  const set = useContext(Ctx);
  const art = data?.hero?.art;
  const image = art?.backdrop ?? art?.poster ?? null;
  useEffect(() => {
    // A page that set its own art while this loaded wins.
    if (image && !saved()?.image) set({ image, tint: art?.bg ?? null });
  }, [image, art?.bg, set]);
  return null;
}
