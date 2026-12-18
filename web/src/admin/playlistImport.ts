/** A limit typed in a box: a whole number in range, null when empty (the server's default), undefined when not valid. */
export function parseLimit(text: string, min: number, max: number): number | null | undefined {
  const t = text.trim();
  if (t === '') return null;
  if (!/^\d+$/.test(t)) return undefined;
  const n = Number(t);
  return n >= min && n <= max ? n : undefined;
}
