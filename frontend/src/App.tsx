import React, { useEffect, useState } from 'react';
import { AppShell } from './components/layout/AppShell';
import { bootstrapTauriSession } from './services/api';
import { useI18nStore } from './store/i18nStore';

export const App: React.FC = () => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const [ready, setReady] = useState(
    () => typeof window === 'undefined' || !(window as any).__TAURI_INTERNALS__
  );

  useEffect(() => {
    if (ready) return;
    let active = true;
    bootstrapTauriSession().finally(() => {
      if (active) setReady(true);
    });
    return () => {
      active = false;
    };
  }, [ready]);

  if (!ready) {
    return (
      <div
        dir={dir}
        role="status"
        aria-live="polite"
        aria-label={t('appInitializingAria')}
        className="flex h-screen w-screen flex-col overflow-hidden bg-studio-canvas text-studio-primary select-none"
      >
        <header className="relative flex h-10 shrink-0 items-center justify-between border-b border-studio-border-subtle bg-studio-surface px-4">
          <div className="flex items-center gap-2.5">
            <span className="h-2 w-2 rounded-full bg-accent-primary" />
            <span className="text-[15px] font-semibold tracking-tight text-studio-primary">
              {t('appTitle')}
            </span>
          </div>
          <div className="h-2 w-24 rounded-full bg-studio-elevated" />
          <div className="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] overflow-hidden bg-studio-elevated">
            <div className="subnova-indeterminate-bar h-full rounded-full bg-accent-primary" />
          </div>
        </header>
        <main className="flex flex-1 items-center justify-center bg-studio-canvas">
          <div className="flex w-48 flex-col items-center gap-3">
            <div className="h-1 w-full overflow-hidden rounded-full bg-studio-elevated">
              <div className="subnova-indeterminate-bar h-full rounded-full bg-accent-primary" />
            </div>
            <span className="text-xs font-medium text-studio-secondary">
              {t('appStartingSession')}
            </span>
          </div>
        </main>
      </div>
    );
  }
  return <AppShell />;
};

export default App;
