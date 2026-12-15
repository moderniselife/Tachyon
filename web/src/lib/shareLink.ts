/** Share a link with the system share sheet, or copy it where there isn't one. */
export async function shareLink(url: string, title: string, text: string): Promise<'shared' | 'copied' | 'failed'> {
  try {
    if (navigator.share) {
      await navigator.share({ title, text, url });
      return 'shared';
    }
    await navigator.clipboard.writeText(url);
    return 'copied';
  } catch (e) {
    // closing the share sheet isn't a failure
    if (e instanceof DOMException && e.name === 'AbortError') return 'shared';
    return 'failed';
  }
}
