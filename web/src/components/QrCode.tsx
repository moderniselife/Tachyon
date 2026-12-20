import { useMemo } from 'react';
import { qrMatrix, qrPath } from '../lib/qr';

/** A QR code drawn client-side (no network, no library): `label` says what it opens. */
export function QrCode({ text, label, className = 'acct-qr' }: { text: string; label: string; className?: string }) {
  const qr = useMemo(() => {
    const m = qrMatrix(text);
    return m ? qrPath(m) : null;
  }, [text]);
  if (!qr) return null;
  return (
    <svg className={className} viewBox={`0 0 ${qr.size} ${qr.size}`} role="img" aria-label={label} shapeRendering="crispEdges">
      <rect width={qr.size} height={qr.size} fill="#fff" />
      <path d={qr.path} fill="#000" />
    </svg>
  );
}
