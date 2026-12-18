import { afterEach, describe, expect, it } from 'vitest';
import { act, type ReactElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import type { RichBlock } from '../api/types';
import { RichText, safeHref } from './RichText';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLElement | null = null;
function render(el: ReactElement) {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(el));
  return { container: host };
}
afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
});

describe('RichText', () => {
  it('draws bold, italic, lists and a link as elements', () => {
    const blocks: RichBlock[] = [
      { type: 'heading', level: 1, spans: [{ text: 'Summary' }] },
      { type: 'paragraph', spans: [{ text: 'A ' }, { text: 'bold', bold: true }, { text: ' and ' }, { text: 'slanted', italic: true }, { text: ' site', href: 'https://example.com/x' }] },
      { type: 'list', ordered: false, start: 1, items: [[{ text: 'one' }], [{ text: 'two' }]] },
      { type: 'quote', spans: [{ text: 'quoted' }] },
    ];
    const { container } = render(<RichText blocks={blocks} />);
    expect(container.querySelector('strong')?.textContent).toBe('bold');
    expect(container.querySelector('em')?.textContent).toBe('slanted');
    expect(container.querySelectorAll('li')).toHaveLength(2);
    expect(container.querySelector('blockquote')?.textContent).toBe('quoted');
    const a = container.querySelector('a')!;
    expect(a.getAttribute('href')).toBe('https://example.com/x');
    expect(a.getAttribute('rel')).toBe('noopener noreferrer nofollow');
    expect(a.getAttribute('target')).toBe('_blank');
  });

  it('never turns text into markup or an unsafe link', () => {
    const blocks: RichBlock[] = [
      { type: 'paragraph', spans: [{ text: '<script>alert(1)</script><img src=x onerror=alert(1)>' }, { text: 'bad', href: 'javascript:alert(1)' }, { text: 'data', href: 'data:text/html,hi' }] },
    ];
    const { container } = render(<RichText blocks={blocks} />);
    expect(container.querySelector('script')).toBeNull();
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('a')).toBeNull();
    expect(container.textContent).toContain('<script>alert(1)</script>');
    expect(container.textContent).toContain('bad');
  });

  it('falls back to the plain text', () => {
    const { container } = render(<RichText fallback="Plain words" />);
    expect(container.textContent).toBe('Plain words');
  });

  it('only allows http and https links', () => {
    for (const ok of ['http://example.com', 'https://example.com/a?b=c#d', 'HTTPS://EXAMPLE.COM']) expect(safeHref(ok)).toBe(ok);
    for (const bad of ['', 'javascript:alert(1)', 'java\tscript:x', 'data:text/html,x', 'file:///etc/passwd', '/relative', '//evil.example', 'mailto:a@b.c', 'https://', 'https://u:p@example.com', 'https://a b', undefined, null]) {
      expect(safeHref(bad as string)).toBeNull();
    }
  });
});
