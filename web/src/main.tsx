import { createRoot } from 'react-dom/client';
import { consumeHandoff } from './lib/handoff';
import { inviteAppLink, sharedAppLink } from './lib/appLink';
import { BrowserRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import '@fontsource-variable/inter/wght.css';
import '@fontsource-variable/geist/wght.css';
import './styles/base.css';
import './styles/glass.css';
import './styles/shell.css';
import './styles/cards.css';
import './styles/pages.css';
import './styles/player.css';
import './styles/lists.css';
import './styles/media.css';
import './styles/workflow.css';
import './styles/tv.css';
import './styles/livetv.css';
import './styles/ai.css';
import './styles/discover.css';
import './styles/youtube.css';
import './styles/categories.css';
import './styles/whattowatch.css';
import App from './App';
import { trackInputModality } from './lib/inputModality';
import { installHoldToAdd } from './lib/holdToAdd';
import { AmbientProvider } from './components/Ambient';
import { ApiError } from './api/client';
import { AuthProvider } from './lib/auth';
import { MusicPlayerProvider } from './lib/musicPlayer';
import { SettingsProvider } from './lib/settings';
import { installTooltips } from './lib/tooltips';

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 20_000,
      refetchOnWindowFocus: false,
      retry: (count, err) => !(err instanceof ApiError && err.status >= 400 && err.status < 500) && count < 2,
    },
  },
});

async function boot() {
  consumeHandoff();
  // A watch party invite opened on a phone: try the app first, once (back here if it isn't there).
  const invite = inviteAppLink(window.location.href) ?? sharedAppLink(window.location.href);
  if (invite) {
    const tried = `tachyon.invite.${window.location.pathname}${window.location.search}`;
    try {
      if (!sessionStorage.getItem(tried)) {
        sessionStorage.setItem(tried, '1');
        window.location.href = invite;
      }
    } catch {
      // private browsing without storage: stay on the page, which has Open in app
    }
  }
  if (import.meta.env.VITE_MOCK === '1') {
    const { installMockApi } = await import('./mock');
    installMockApi();
  }
  installTooltips();
  createRoot(document.getElementById('root')!).render(
    <QueryClientProvider client={queryClient}>
      <SettingsProvider>
        <BrowserRouter>
          <AuthProvider>
            <MusicPlayerProvider>
              <AmbientProvider>
                <App />
              </AmbientProvider>
            </MusicPlayerProvider>
          </AuthProvider>
        </BrowserRouter>
      </SettingsProvider>
    </QueryClientProvider>,
  );
}

void boot();
trackInputModality();
installHoldToAdd();
