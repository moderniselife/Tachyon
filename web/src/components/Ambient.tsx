import { createContext, useContext, useEffect, useState, type ReactNode } from 'react';
import { mediaUrl } from '../api/client';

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

/** The fixed, blurred art behind the whole interface (docs/design.md, "ambient backdrop"). Two
 *  layers crossfade so a change of subject melts rather than cuts. */
export function AmbientProvider({ children }: { children: ReactNode }) {
  const [layers, setLayers] = useState<{ a: string | null; b: string | null; front: 'a' | 'b' }>({ a: null, b: null, front: 'a' });
  const [tint, setTint] = useState<string | null>(null);
  const [set] = useState(() => (art: AmbientArt | null) => {
    if (!art) return;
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
