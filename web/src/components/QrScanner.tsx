import { useEffect, useRef, useState } from 'react';

interface Detector {
  detect(source: CanvasImageSource): Promise<{ rawValue: string }[]>;
}
type DetectorCtor = new (opts: { formats: string[] }) => Detector;

/** The browser's own QR reader (Chrome, Edge and Safari have one; Firefox does not). */
export function canScanQr(): boolean {
  return typeof navigator !== 'undefined' && !!navigator.mediaDevices?.getUserMedia && 'BarcodeDetector' in window;
}

/** Looks through the camera for a QR code and hands over its text once. */
export function QrScanner({ onCode, onClose }: { onCode: (text: string) => void; onClose: () => void }) {
  const video = useRef<HTMLVideoElement>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    let stream: MediaStream | null = null;
    let timer = 0;
    (async () => {
      try {
        const Detector = (window as unknown as { BarcodeDetector: DetectorCtor }).BarcodeDetector;
        const detector = new Detector({ formats: ['qr_code'] });
        stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' } });
        if (!live || !video.current) return;
        video.current.srcObject = stream;
        await video.current.play();
        const look = async () => {
          if (!live || !video.current) return;
          try {
            const found = await detector.detect(video.current);
            if (found[0]?.rawValue) {
              live = false;
              onCode(found[0].rawValue);
              return;
            }
          } catch {
            /* a frame that could not be read: try the next */
          }
          timer = window.setTimeout(look, 250);
        };
        void look();
      } catch {
        setError('Could not use the camera. Allow it for this page, or type the code instead.');
      }
    })();
    return () => {
      live = false;
      window.clearTimeout(timer);
      stream?.getTracks().forEach((t) => t.stop());
    };
  }, [onCode]);

  return (
    <div className="pair-scan">
      {error ? <p className="set-note" role="alert">{error}</p> : <video ref={video} muted playsInline aria-label="Camera" />}
      <button type="button" className="btn focusable" onClick={onClose}>Close camera</button>
    </div>
  );
}
