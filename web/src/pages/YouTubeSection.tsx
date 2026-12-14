import { useEffect, useRef } from 'react';
import { useYouTubeStatus } from '../api/youtube';
import { YouTubeSignIn } from '../components/YouTube';

/** The YouTube part of Settings: sign in with this profile's own account. */
export default function YouTubeSection() {
  const { data } = useYouTubeStatus();
  const ref = useRef<HTMLElement>(null);
  // /settings#youtube (from "Sign in to YouTube" buttons) lands here
  useEffect(() => {
    if (data && window.location.hash === '#youtube') ref.current?.scrollIntoView({ block: 'start' });
  }, [data]);
  if (!data?.enabled || data.restricted) return null;
  return (
    <section className="set-section" id="youtube" ref={ref} aria-labelledby="set-youtube">
      <h2 id="set-youtube">YouTube</h2>
      <YouTubeSignIn />
    </section>
  );
}
