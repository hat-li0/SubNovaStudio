import React, { useEffect, useState } from 'react';
import { AppShell } from './components/layout/AppShell';
import { bootstrapTauriSession } from './services/api';

export const App: React.FC = () => {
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
        role="status"
        aria-live="polite"
        aria-label="Initializing SubNova Studio"
        className="flex h-screen w-screen flex-col overflow-hidden bg-[#090B0E] text-slate-200 select-none"
      >
        <header className="relative flex h-11 shrink-0 items-center justify-between border-b border-white/[0.06] bg-[#0D1016] px-4">
          <div className="flex items-center gap-2.5">
            <span className="h-2 w-2 rounded-full bg-amber-500/90 shadow-[0_0_8px_rgba(245,158,11,0.5)]" />
            <span className="text-xs font-semibold tracking-wider text-slate-300 uppercase">
              SubNova Studio
            </span>
          </div>
          <div className="h-2 w-24 rounded-full bg-white/[0.05]" />
          <div className="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] overflow-hidden bg-white/[0.04]">
            <div className="subnova-indeterminate-bar h-full rounded-full bg-gradient-to-r from-amber-500/0 via-amber-400 to-amber-500/0" />
          </div>
        </header>
        <main className="flex flex-1 items-center justify-center bg-[#090B0E]">
          <div className="flex w-48 flex-col items-center gap-3">
            <div className="h-1 w-full overflow-hidden rounded-full bg-white/[0.06]">
              <div className="subnova-indeterminate-bar h-full rounded-full bg-amber-500/80" />
            </div>
            <span className="text-[11px] font-medium tracking-wide text-slate-500">
              Starting studio session...
            </span>
          </div>
        </main>
      </div>
    );
  }
  return <AppShell />;
};

export default App;
