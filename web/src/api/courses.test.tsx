import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { api } from './client';
import { useCourseSpeed } from './courses';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.restoreAllMocks();
});

describe('the speed remembered per course', () => {
  it('saves a speed with PUT and goes back to normal with DELETE', async () => {
    (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    const put = vi.spyOn(api, 'put').mockResolvedValue({ speed: 1.5 });
    const del = vi.spyOn(api, 'del').mockResolvedValue(undefined as never);
    let save: (s: number) => void = () => undefined;
    function Probe() {
      save = useCourseSpeed('9').mutate;
      return null;
    }
    host = document.createElement('div');
    root = createRoot(host);
    await act(async () => root!.render(<QueryClientProvider client={new QueryClient()}><Probe /></QueryClientProvider>));
    await act(async () => save(1.5));
    expect(put).toHaveBeenCalledWith('/courses/9/speed', { speed: 1.5 });
    await act(async () => save(1));
    expect(del).toHaveBeenCalledWith('/courses/9/speed');
  });
});
