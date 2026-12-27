import { Component, ErrorInfo, ReactNode } from 'react';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  children: ReactNode;
}

interface State {
  hasError: boolean;
  error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
  public state: State = {
    hasError: false,
    error: null,
  };

  public static getDerivedStateFromError(error: Error): State {
    return { hasError: true, error };
  }

  public componentDidCatch(error: Error, errorInfo: ErrorInfo) {
    console.error('Uncaught error caught by SubNova ErrorBoundary:', error, errorInfo);
  }

  private handleReload = () => {
    window.location.reload();
  };

  private handleResetStorage = () => {
    try {
      Object.keys(localStorage)
        .filter((k) => k.toLowerCase().startsWith('subnova'))
        .forEach((k) => localStorage.removeItem(k));
    } catch {
      // Ignore
    }
    window.location.reload();
  };

  public render() {
    if (this.state.hasError) {
      const { t, dir } = useI18nStore.getState();
      return (
        <div dir={dir} className="min-h-screen bg-studio-canvas text-studio-primary flex items-center justify-center p-6">
          <div className="max-w-md w-full bg-studio-surface border border-studio-border rounded-panel p-6 shadow-2xl text-center">
            <div className="w-12 h-12 rounded-full bg-status-danger/15 border border-status-danger/35 text-status-danger mx-auto flex items-center justify-center text-2xl font-bold mb-4">
              !
            </div>
            <h1 className="text-xl font-bold mb-2">{t('errBoundaryTitle')}</h1>
            <p className="text-xs text-studio-secondary mb-4">
              {t('errBoundaryDesc')}
            </p>
            {this.state.error && (
              <pre dir="ltr" className="text-[11px] font-mono bg-studio-canvas border border-studio-border-subtle p-3 rounded-control text-status-danger text-left overflow-x-auto max-h-36 mb-4">
                {this.state.error.message || String(this.state.error)}
              </pre>
            )}
            <div className="flex gap-2">
              <button
                onClick={this.handleReload}
                className="flex-1 px-4 py-2 bg-accent-primary hover:bg-accent-hover text-accent-ink rounded-control text-sm font-semibold transition-colors"
              >
                {t('errBoundaryReloadBtn')}
              </button>
              <button
                onClick={this.handleResetStorage}
                className="px-3 py-2 bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-secondary hover:text-studio-primary rounded-control text-xs transition-colors"
                title={t('errBoundaryResetCacheTitle')}
              >
                {t('errBoundaryResetCacheBtn')}
              </button>
            </div>
          </div>
        </div>
      );
    }

    return this.props.children;
  }
}

export default ErrorBoundary;
