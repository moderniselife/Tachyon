import type { ReactNode } from 'react';
import type { RichBlock, RichSpan } from '../api/types';

/** The address if it is safe to open from a description: http or https with a host, nothing else. */
export function safeHref(url: string | undefined | null): string | null {
  if (!url || url.length > 2048 || /[\s<>"\\`]/.test(url)) return null;
  for (let i = 0; i < url.length; i++) if (url.charCodeAt(i) < 0x20 || url.charCodeAt(i) === 0x7f) return null;
  const m = /^https?:\/\/([^/?#]*)/i.exec(url);
  if (!m || !m[1] || m[1].includes('@')) return null;
  try {
    const u = new URL(url);
    return u.protocol === 'http:' || u.protocol === 'https:' ? url : null;
  } catch {
    return null;
  }
}

function Spans({ spans }: { spans: RichSpan[] }) {
  return (
    <>
      {spans.map((s, i) => {
        let node: ReactNode = s.text;
        if (s.bold) node = <strong>{node}</strong>;
        if (s.italic) node = <em>{node}</em>;
        const href = safeHref(s.href);
        if (href) {
          node = (
            <a href={href} target="_blank" rel="noopener noreferrer nofollow">
              {node}
            </a>
          );
        }
        return <span key={i}>{node}</span>;
      })}
    </>
  );
}

/**
 * A description drawn from the server's structured blocks (never as HTML). Falls back to the plain
 * text when the server sent no blocks (older servers, or nothing formatted).
 */
export function RichText({
  blocks,
  fallback,
  className = '',
}: {
  blocks?: RichBlock[] | null;
  fallback?: string | null;
  className?: string;
}) {
  if (!blocks || blocks.length === 0) {
    return fallback ? <p className={className}>{fallback}</p> : null;
  }
  return (
    <div className={`rich ${className}`.trim()}>
      {blocks.map((b, i) => {
        switch (b.type) {
          case 'heading': {
            const level = Math.min(Math.max(b.level, 1), 6);
            return (
              <p key={i} className={`rich-h rich-h${level}`} role="heading" aria-level={Math.min(level + 1, 6)}>
                <Spans spans={b.spans} />
              </p>
            );
          }
          case 'quote':
            return (
              <blockquote key={i} className="rich-quote">
                <Spans spans={b.spans} />
              </blockquote>
            );
          case 'list': {
            const Tag = b.ordered ? 'ol' : 'ul';
            return (
              <Tag key={i} className="rich-list" start={b.ordered ? b.start : undefined}>
                {b.items.map((it, j) => (
                  <li key={j}>
                    <Spans spans={it} />
                  </li>
                ))}
              </Tag>
            );
          }
          default:
            return (
              <p key={i} className="rich-p">
                <Spans spans={b.spans} />
              </p>
            );
        }
      })}
    </div>
  );
}
