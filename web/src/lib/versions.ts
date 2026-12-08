import type { Version } from '../api/types';
import { fmtBytes } from './format';

/** "4K HDR10 · Remux · Atmos · 58.2 GB" for a picker row. */
export function versionText(v: Version): string {
  return `${v.label} · ${fmtBytes(v.size, 1)}`;
}

/** The version the server plays by default, else the first (they come best first). */
export function defaultVersion(versions: Version[] | undefined): Version | undefined {
  return versions?.find((v) => v.preferred) ?? versions?.[0];
}

/** Editions present, in order of first appearance (`null` is the unlabelled cut). */
export function editionsOf(versions: Version[]): (string | null)[] {
  const out: (string | null)[] = [];
  for (const v of versions) if (!out.includes(v.edition)) out.push(v.edition);
  return out;
}

export function editionName(e: string | null): string {
  return e ?? 'Standard';
}

/** Versions grouped by edition, each group best first. */
export function groupByEdition(versions: Version[]): { edition: string | null; versions: Version[] }[] {
  return editionsOf(versions).map((edition) => ({ edition, versions: versions.filter((v) => v.edition === edition) }));
}
