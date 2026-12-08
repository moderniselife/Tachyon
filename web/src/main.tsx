import { createRoot } from 'react-dom/client';
import { consumeHandoff } from './lib/handoff';
import { BrowserRouter } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import '@fontsource/inter/latin-400.css';
import '@fontsource/inter/latin-500.css';
import '@fontsource/inter/latin-600.css';
import '@fontsource/space-grotesk/latin-500.css';
import '@fontsource/space-grotesk/latin-600.css';
import '@fontsource/space-grotesk/latin-700.css';
import './styles/base.css';
import './styles/shell.css';
import './styles/cards.css';
import './styles/pages.css';
import './styles/player.css';
import './styles/lists.css';
import './styles/media.css';
import './styles/tv.css';
import './styles/livetv.css';
import './styles/ai.css';
import App from './App';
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
              <App />
            </MusicPlayerProvider>
          </AuthProvider>
        </BrowserRouter>
      </SettingsProvider>
    </QueryClientProvider>,
  );
}

void boot();
