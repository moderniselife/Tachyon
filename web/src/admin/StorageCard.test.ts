import { describe, expect, it } from 'vitest';
import { moveLine, type DataMoveStatus } from './StorageCard';

const base: DataMoveStatus = { phase: 'copying', from: '/a', to: '/mnt/tank/tachyon', copiedBytes: 50e9, totalBytes: 200e9, files: 10, message: null };

describe('moveLine', () => {
  it('says how far the copy has got and that it gives way to viewers', () => {
    const line = moveLine(base);
    expect(line).toContain('/mnt/tank/tachyon');
    expect(line).toMatch(/of/);
    expect(line).toContain('Pauses while someone is watching');
  });
  it('passes the server message through for the later phases', () => {
    expect(moveLine({ ...base, phase: 'waiting', message: 'Copied. Switching over soon.' })).toBe('Copied. Switching over soon.');
    expect(moveLine({ ...base, phase: 'idle' })).toBe('');
  });
});
