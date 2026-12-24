import { useState } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

/** An admin stopped the stream you were watching: the player brings you back to the page you came
 *  from with their words in the route state (`stopMessage`), and this shows them until you say OK. */
export function StopNotice() {
  const location = useLocation();
  const navigate = useNavigate();
  const [message, setMessage] = useState<string | null>(() => (location.state as { stopMessage?: string } | null)?.stopMessage ?? null);
  if (!message) return null;
  return (
    <div className="tp-stopped" role="alert">
      <span>{message}</span>
      <button
        type="button"
        className="btn btn-sm focusable"
        autoFocus
        onClick={() => {
          setMessage(null);
          navigate(location.pathname + location.search, { replace: true, state: null });
        }}
      >
        OK
      </button>
    </div>
  );
}
