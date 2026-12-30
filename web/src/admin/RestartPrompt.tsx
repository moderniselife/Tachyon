import { useRestartNow } from './api';
import type { SaveResult, SettingItem } from './types';

/** The names of the settings (as people read them) from their keys. */
export function labelsOf(keys: string[], items: Pick<SettingItem, 'key' | 'label'>[]): string {
  return keys.map((k) => items.find((i) => i.key === k)?.label ?? k).join(', ');
}

/** Right after a save: what needs a restart, with Restart now or Later; and why tachyon.toml was not written, if it was not. */
export function SavePrompt({ result, items, canRestart, onClose }: { result: SaveResult; items: Pick<SettingItem, 'key' | 'label'>[]; canRestart: boolean; onClose: () => void }) {
  const restart = useRestartNow();
  const needs = result.restartRequired.length > 0;
  const fileError = result.file?.error;
  if (!needs && !fileError) return null;
  return (
    <div className="ad-callout" role="alertdialog" aria-label="After saving">
      {needs && (
        <>
          <p>
            <strong>This change requires a restart.</strong> {labelsOf(result.restartRequired, items)} {result.restartRequired.length === 1 ? 'applies' : 'apply'} after Tachyon restarts. Everything else you saved is already in use.
          </p>
          <div className="ad-form-actions">
            {canRestart ? (
              <button type="button" className="btn btn-primary focusable" disabled={restart.isPending} onClick={() => restart.mutate(undefined, { onSuccess: onClose })}>
                {restart.isPending ? 'Restarting…' : 'Restart now'}
              </button>
            ) : (
              <span className="ad-hint">Tachyon is not running under systemd or Docker, so restart it yourself.</span>
            )}
            <button type="button" className="btn focusable" onClick={onClose}>Later</button>
          </div>
          {canRestart && <p className="ad-hint">If anyone is watching, their apps are warned and Tachyon restarts 30 seconds later.</p>}
        </>
      )}
      {fileError && <p className={needs ? 'ad-hint' : undefined}>Your changes are saved, but {fileError}.</p>}
    </div>
  );
}

/** Stays on the page while saved values differ from what the server is running with. */
export function RestartBanner({ pending, items, canRestart }: { pending: string[]; items: Pick<SettingItem, 'key' | 'label'>[]; canRestart: boolean }) {
  const restart = useRestartNow();
  if (!pending.length) return null;
  return (
    <div className="ad-callout ad-warn" role="status">
      <p>
        <strong>Restart pending.</strong> Saved, but not in use until Tachyon restarts: {labelsOf(pending, items)}.
      </p>
      {canRestart ? (
        <div className="ad-form-actions">
          <button type="button" className="btn btn-primary focusable" disabled={restart.isPending} onClick={() => restart.mutate()}>
            {restart.isPending ? 'Restarting…' : 'Restart now'}
          </button>
        </div>
      ) : (
        <p className="ad-hint">Tachyon is not running under systemd or Docker, so restart it yourself.</p>
      )}
    </div>
  );
}
