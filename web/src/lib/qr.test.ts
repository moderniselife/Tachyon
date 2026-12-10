import { describe, expect, it } from 'vitest';
import { qrMatrix, qrPath } from './qr';

describe('qrMatrix', () => {
  it('picks the smallest version and draws the finder patterns', () => {
    const m = qrMatrix('hello')!;
    expect(m.length).toBe(21);
    // top-left finder: dark ring, light ring, dark 3x3 core
    expect(m[0].slice(0, 7)).toEqual([true, true, true, true, true, true, true]);
    expect(m[1].slice(0, 7)).toEqual([true, false, false, false, false, false, true]);
    expect(m[3].slice(0, 7)).toEqual([true, false, true, true, true, false, true]);
    expect(m[7][7]).toBe(false);
  });

  it('fits an otpauth link and grows with longer text', () => {
    const url = 'otpauth://totp/Tachyon:joe?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=Tachyon&algorithm=SHA1&digits=6&period=30';
    const m = qrMatrix(url)!;
    expect(m.length).toBe(45); // version 7, with version information
    expect(qrMatrix(url + 'x'.repeat(200))!.length).toBeGreaterThan(45);
    expect(qrMatrix('x'.repeat(3000))).toBeNull();
  });

  it('renders a path with a quiet zone', () => {
    const { size, path } = qrPath(qrMatrix('hello')!);
    expect(size).toBe(29);
    expect(path.startsWith('M4 4h1v1h-1z')).toBe(true);
  });
});
