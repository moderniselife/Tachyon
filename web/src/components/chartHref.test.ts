import { describe, expect, it } from 'vitest';
import type { Chart } from '../api/charts';
import { chartHref } from './Charts';

const chart = (id: string, service?: string) => ({ id, service, name: id, kind: 'official', items: [] }) as unknown as Chart;

describe('chartHref', () => {
  it('opens New & Hot on the Top 10 tab at the chart\'s service and kind', () => {
    expect(chartHref(chart('netflix-films', 'netflix'))).toBe('/new?tab=top&service=netflix&kind=films');
    expect(chartHref(chart('netflix-shows', 'netflix'))).toBe('/new?tab=top&service=netflix');
    expect(chartHref(chart('custom-7'))).toBe('/new?tab=top&service=custom-7');
  });
});
