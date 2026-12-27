import { describe, expect, it } from 'vitest';
import { ApiError } from '../api/client';
import { CHANNEL_UNAVAILABLE, STREAM_STOPPED, TITLE_MISSING, playbackErrorText, stoppedFromResponse, stoppedMessage } from './playbackErrors';

describe('playbackErrorText', () => {
  it('uses the server words', () => {
    expect(playbackErrorText(new ApiError(424, 'channel_unavailable', CHANNEL_UNAVAILABLE), 'x')).toBe(CHANNEL_UNAVAILABLE);
  });
  it('falls back to the default for the code when no words came', () => {
    expect(playbackErrorText(new ApiError(404, 'title_missing', ''), 'x')).toBe(TITLE_MISSING);
    expect(playbackErrorText(new ApiError(424, 'channel_unavailable', ''), 'x')).toBe(CHANNEL_UNAVAILABLE);
  });
  it('keeps the message of codes it does not know', () => {
    expect(playbackErrorText(new ApiError(500, 'internal', 'Boom'), 'x')).toBe('Boom');
    expect(playbackErrorText(new ApiError(500, 'internal', ''), 'x')).toBe('x');
    expect(playbackErrorText(new Error('offline'), 'x')).toBe('offline');
  });
});

describe('stream stopped', () => {
  it('carries the admin message, or the default when blank', () => {
    expect(stoppedMessage(new ApiError(410, 'stream_stopped', 'Back in 10 minutes'))).toBe('Back in 10 minutes');
    expect(stoppedMessage(new ApiError(410, 'stream_stopped', ' '))).toBe(STREAM_STOPPED);
    expect(stoppedMessage(new ApiError(404, 'title_missing', ''))).toBeNull();
  });
  it('is read from an hls.js response', () => {
    const body = JSON.stringify({ error: { code: 'stream_stopped', message: 'Maintenance' } });
    expect(stoppedFromResponse({ code: 410, data: body })).toBe('Maintenance');
    expect(stoppedFromResponse({ code: 410, data: new TextEncoder().encode(body).buffer })).toBe('Maintenance');
    expect(stoppedFromResponse({ code: 410, data: undefined })).toBe(STREAM_STOPPED);
    expect(stoppedFromResponse({ code: 404, data: body })).toBeNull();
  });
});

describe('sessionEndedFromResponse', () => {
  it('knows the session_ended body and nothing else', async () => {
    const { sessionEndedFromResponse } = await import('./playbackErrors');
    const body = (code: string) => JSON.stringify({ error: { code, message: 'x' } });
    expect(sessionEndedFromResponse({ code: 410, data: body('session_ended') })).toBe(true);
    expect(sessionEndedFromResponse({ code: 410, data: body('stream_stopped') })).toBe(false);
    expect(sessionEndedFromResponse({ code: 502, data: body('session_ended') })).toBe(false);
    expect(sessionEndedFromResponse(undefined)).toBe(false);
  });
});
