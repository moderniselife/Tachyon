import { useId, type ReactNode } from 'react';
import { useWidth } from './ui';

const PAD = { l: 34, r: 8, t: 10, b: 24 };

/** A round axis maximum at or above `max`: 1, 2, 5 times a power of ten. */
export function niceMax(max: number): number {
  if (max <= 0) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(max)));
  const f = max / p;
  return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * p;
}

export interface Bar {
  key: string;
  label: string;
  value: number;
  title: string;
}

export function BarChart({ data, height = 190, ariaLabel, color = 'var(--accent)' }: { data: Bar[]; height?: number; ariaLabel: string; color?: string }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const w = Math.max(width, 240);
  const max = niceMax(Math.max(0, ...data.map((d) => d.value)));
  const iw = w - PAD.l - PAD.r;
  const ih = height - PAD.t - PAD.b;
  const step = iw / Math.max(1, data.length);
  const bw = Math.max(2, Math.min(28, step * 0.68));
  const every = Math.max(1, Math.ceil(data.length / Math.max(2, Math.floor(iw / 64))));
  const ticks = [0, 0.5, 1].map((f) => f * max);
  return (
    <div ref={ref} className="ad-chart">
      <svg width={w} height={height} viewBox={`0 0 ${w} ${height}`} role="img" aria-label={ariaLabel}>
        {ticks.map((t) => {
          const y = PAD.t + ih - (t / max) * ih;
          return (
            <g key={t}>
              <line x1={PAD.l} x2={w - PAD.r} y1={y} y2={y} stroke="rgba(255,255,255,0.08)" strokeDasharray={t === 0 ? undefined : '3 4'} />
              <text x={PAD.l - 8} y={y + 4} textAnchor="end" className="ad-axis">{Number.isInteger(t) ? t : t.toFixed(1)}</text>
            </g>
          );
        })}
        {data.map((d, i) => {
          const h = (d.value / max) * ih;
          const x = PAD.l + i * step + (step - bw) / 2;
          return (
            <g key={d.key}>
              <rect x={x} y={PAD.t + ih - h} width={bw} height={Math.max(d.value > 0 ? 2 : 0, h)} rx={Math.min(4, bw / 2)} fill={color}>
                <title>{d.title}</title>
              </rect>
              {i % every === 0 && <text x={x + bw / 2} y={height - 6} textAnchor="middle" className="ad-axis">{d.label}</text>}
            </g>
          );
        })}
      </svg>
    </div>
  );
}

/** A small live line: values in 0..100, newest last. */
export function Sparkline({ values, ariaLabel, height = 48, color = 'var(--accent)' }: { values: number[]; ariaLabel: string; height?: number; color?: string }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const gid = useId();
  const w = Math.max(width, 80);
  const n = Math.max(values.length, 2);
  const pts = values.map((v, i) => [(i / (n - 1)) * (w - 2) + 1, height - 3 - (Math.max(0, Math.min(100, v)) / 100) * (height - 8)] as const);
  const line = pts.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join(' ');
  const area = pts.length ? `${line} L${pts[pts.length - 1][0].toFixed(1)} ${height} L${pts[0][0].toFixed(1)} ${height} Z` : '';
  return (
    <div ref={ref} className="ad-chart">
      <svg width={w} height={height} viewBox={`0 0 ${w} ${height}`} role="img" aria-label={ariaLabel}>
        <defs>
          <linearGradient id={gid} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor={color} stopOpacity="0.35" />
            <stop offset="1" stopColor={color} stopOpacity="0" />
          </linearGradient>
        </defs>
        {area && <path d={area} fill={`url(#${gid})`} />}
        {line && <path d={line} fill="none" stroke={color} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />}
      </svg>
    </div>
  );
}

export interface Slice {
  key: string;
  label: string;
  value: number;
  color: string;
}

export function Donut({ slices, centre, ariaLabel }: { slices: Slice[]; centre?: ReactNode; ariaLabel: string }) {
  const total = slices.reduce((a, s) => a + s.value, 0);
  const R = 52;
  const C = 2 * Math.PI * R;
  let offset = 0;
  return (
    <div className="ad-donut">
      <div className="ad-donut-chart">
        <svg width="140" height="140" viewBox="0 0 140 140" role="img" aria-label={ariaLabel}>
          <circle cx="70" cy="70" r={R} fill="none" stroke="rgba(255,255,255,0.08)" strokeWidth="18" />
          {total > 0 &&
            slices.filter((s) => s.value > 0).map((s) => {
              const len = (s.value / total) * C;
              const el = (
                <circle key={s.key} cx="70" cy="70" r={R} fill="none" stroke={s.color} strokeWidth="18" strokeDasharray={`${Math.max(0, len - 2)} ${C - Math.max(0, len - 2)}`} strokeDashoffset={-offset} transform="rotate(-90 70 70)">
                  <title>{`${s.label}: ${s.value.toLocaleString('en-US')}`}</title>
                </circle>
              );
              offset += len;
              return el;
            })}
        </svg>
        {centre && <div className="ad-donut-centre">{centre}</div>}
      </div>
      <ul className="ad-legend">
        {slices.map((s) => (
          <li key={s.key}>
            <i style={{ background: s.color }} aria-hidden="true" />
            <span>{s.label}</span>
            <strong>{total ? `${Math.round((s.value / total) * 100)}%` : '0%'}</strong>
          </li>
        ))}
      </ul>
    </div>
  );
}

export function HBars({ items, format = (n) => n.toLocaleString('en-US'), color = 'var(--accent)' }: { items: { key: string; label: string; value: number; sub?: string }[]; format?: (n: number) => string; color?: string }) {
  const max = Math.max(1, ...items.map((i) => i.value));
  return (
    <ul className="ad-hbars">
      {items.map((i) => (
        <li key={i.key}>
          <div className="ad-hbar-top"><span className="ad-hbar-label">{i.label}</span><span className="ad-hbar-value">{format(i.value)}</span></div>
          <div className="ad-hbar" aria-hidden="true"><i style={{ width: `${(i.value / max) * 100}%`, background: color }} /></div>
          {i.sub && <span className="ad-hbar-sub">{i.sub}</span>}
        </li>
      ))}
    </ul>
  );
}

/** Library sizes as one stacked bar with a legend. */
export function Stacked({ parts, format }: { parts: { key: string; label: string; value: number; color: string }[]; format: (n: number) => string }) {
  const total = parts.reduce((a, p) => a + p.value, 0);
  return (
    <div className="ad-stacked">
      <div className="ad-stack-bar" role="img" aria-label={parts.map((p) => `${p.label} ${format(p.value)}`).join(', ')}>
        {parts.filter((p) => p.value > 0).map((p) => <i key={p.key} style={{ width: `${(p.value / total) * 100}%`, background: p.color }} title={`${p.label}: ${format(p.value)}`} />)}
      </div>
      <ul className="ad-legend ad-legend-row">
        {parts.map((p) => <li key={p.key}><i style={{ background: p.color }} aria-hidden="true" /><span>{p.label}</span><strong>{format(p.value)}</strong></li>)}
      </ul>
    </div>
  );
}

export const SERIES = ['#7C9CFF', '#5EEAD4', '#F0B35A', '#F472B6', '#A78BFA', '#94A3B8'];
