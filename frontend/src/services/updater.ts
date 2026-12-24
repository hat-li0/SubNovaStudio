import { create } from 'zustand';
import type { Update } from '@tauri-apps/plugin-updater';
import { translate } from '../store/i18nStore';

export type UpdateCheckResult = {
  status: 'available' | 'up_to_date' | 'unsupported' | 'error';
  version?: string;
  message?: string;
};

interface UpdaterState {
  pendingUpdate: Update | null;
  availableVersion: string | null;
  releaseNotes: string | null;
  releaseDate: string | null;
  isModalOpen: boolean;
  isChecking: boolean;
  isInstalling: boolean;
  downloadPercent: number;
  downloadedBytes: number;
  totalBytes: number;
  downloadFinished: boolean;
  installError: string | null;
}

export const useUpdaterStore = create<UpdaterState>(() => ({
  pendingUpdate: null,
  availableVersion: null,
  releaseNotes: null,
  releaseDate: null,
  isModalOpen: false,
  isChecking: false,
  isInstalling: false,
  downloadPercent: 0,
  downloadedBytes: 0,
  totalBytes: 0,
  downloadFinished: false,
  installError: null,
}));

export function isDesktopTauri(): boolean {
  return typeof window !== 'undefined' && Boolean((window as any).__TAURI_INTERNALS__);
}

export async function getCurrentAppVersion(): Promise<string> {
  if (!isDesktopTauri()) {
    return '2.0.0';
  }
  try {
    const { getVersion } = await import('@tauri-apps/api/app');
    return await getVersion();
  } catch {
    return '2.0.0';
  }
}

export async function checkForAppUpdate(silent: boolean): Promise<UpdateCheckResult> {
  if (!isDesktopTauri()) {
    return {
      status: 'unsupported',
      message: translate('updaterDesktopOnly'),
    };
  }

  useUpdaterStore.setState({ isChecking: true, installError: null });
  try {
    const { check } = await import('@tauri-apps/plugin-updater');
    const update = await check();
    if (update) {
      useUpdaterStore.setState({
        pendingUpdate: update,
        availableVersion: update.version,
        releaseNotes: update.body ?? null,
        releaseDate: update.date ?? null,
        isModalOpen: true,
        isChecking: false,
        downloadPercent: 0,
        downloadedBytes: 0,
        totalBytes: 0,
        downloadFinished: false,
        installError: null,
      });
      return { status: 'available', version: update.version };
    }

    useUpdaterStore.setState({ isChecking: false });
    return {
      status: 'up_to_date',
      message: translate('updaterUpToDate'),
    };
  } catch {
    useUpdaterStore.setState({ isChecking: false });
    if (silent) {
      return { status: 'error' };
    }
    return {
      status: 'error',
      message: translate('updaterCheckFailed'),
    };
  }
}

export async function installAvailableUpdate(): Promise<void> {
  const { pendingUpdate, isInstalling } = useUpdaterStore.getState();
  if (!pendingUpdate || isInstalling) {
    return;
  }

  useUpdaterStore.setState({
    isInstalling: true,
    downloadPercent: 0,
    downloadedBytes: 0,
    totalBytes: 0,
    downloadFinished: false,
    installError: null,
  });

  let downloaded = 0;
  let total = 0;

  try {
    await pendingUpdate.downloadAndInstall((event) => {
      if (event.event === 'Started') {
        total = event.data.contentLength ?? 0;
        downloaded = 0;
        useUpdaterStore.setState({
          totalBytes: total,
          downloadedBytes: 0,
          downloadPercent: 0,
          downloadFinished: false,
        });
      } else if (event.event === 'Progress') {
        downloaded += event.data.chunkLength;
        const pct = total > 0 ? Math.max(0, Math.min(100, Math.round((downloaded / total) * 100))) : 0;
        useUpdaterStore.setState({
          downloadedBytes: downloaded,
          totalBytes: total,
          downloadPercent: pct,
        });
      } else if (event.event === 'Finished') {
        useUpdaterStore.setState({
          downloadPercent: 100,
          downloadFinished: true,
        });
      }
    });

    const { relaunch } = await import('@tauri-apps/plugin-process');
    await relaunch();
  } catch {
    useUpdaterStore.setState({
      isInstalling: false,
      installError: translate('updaterInstallFailed'),
    });
  }
}

export function dismissUpdateModal(): void {
  if (useUpdaterStore.getState().isInstalling) {
    return;
  }
  useUpdaterStore.setState({ isModalOpen: false });
}
