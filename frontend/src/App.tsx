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

  if (!ready) return null;
  return <AppShell />;
};

export default App;
