import { createRoot } from 'react-dom/client';
import { consumeHandoff } from './lib/handoff';
import { BrowserRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import '@fontsource-variable/inter/wght.css';
import '@fontsource-variable/instrument-sans/wght.css';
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
import App from './App';
import { trackInputModality } from './lib/inputModality';
import { AmbientProvider } from './components/Ambient';
import { ApiError } from './api/client';
import { AuthProvider } from './lib/auth';
import { MusicPlayerProvider } from './lib/musicPlayer';
import { SettingsProvider } from './lib/settings';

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
  if (import.meta.env.VITE_MOCK === '1') {
    const { installMockApi } = await import('./mock');
    installMockApi();
  }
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
