import { create } from 'zustand';
import type { Update } from '@tauri-apps/plugin-updater';
import { translate } from '../store/i18nStore';

export const UNKNOWN_APP_VERSION = 'unknown';

export type UpdaterErrorCode =
  | 'network'
  | 'manifest_missing'
  | 'signature'
  | 'manifest_invalid'
  | 'unknown';

export type UpdateCheckResult = {
  status: 'available' | 'up_to_date' | 'unsupported' | 'error';
  version?: string;
  message?: string;
  errorCode?: UpdaterErrorCode;
  technicalDetail?: string;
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
  installErrorDetail: string | null;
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
  installErrorDetail: null,
}));

function sanitizeUpdaterError(err: unknown): string {
  let raw = '';
  if (err instanceof Error) {
    raw = err.message || err.name;
  } else if (typeof err === 'string') {
    raw = err;
  } else {
    try {
      raw = JSON.stringify(err);
    } catch {
      raw = String(err);
    }
  }
  const redacted = raw
    .replace(/\bBearer\s+[A-Za-z0-9._~+/=-]+/gi, 'Bearer [REDACTED]')
    .replace(/\b(token|sig|jwt)=([^&\s]+)/gi, '$1=[REDACTED]');
  const collapsed = redacted.replace(/\s+/g, ' ').trim();
  if (!collapsed) {
    return 'Unknown updater error';
  }
  return collapsed.length > 400 ? `${collapsed.slice(0, 397)}...` : collapsed;
}

function classifyUpdaterError(
  detail: string,
  phase: 'check' | 'install'
): { code: UpdaterErrorCode; message: string } {
  const lower = detail.toLowerCase();
  if (/\b404\b|not found|latest\.json/.test(lower)) {
    return { code: 'manifest_missing', message: translate('updaterErrorManifestMissing') };
  }
  if (/signature|pubkey|public key|minisign|verify/.test(lower)) {
    return { code: 'signature', message: translate('updaterErrorSignature') };
  }
  if (/json|parse|deserialize|platform|target|semver|missing field/.test(lower)) {
    return { code: 'manifest_invalid', message: translate('updaterErrorManifestInvalid') };
  }
  if (/network|dns|timeout|timed out|connect|offline|enotfound|econnrefused|reqwest|failed to send request/.test(lower)) {
    return { code: 'network', message: translate('updaterErrorNetwork') };
  }
  return {
    code: 'unknown',
    message: phase === 'install' ? translate('updaterInstallFailed') : translate('updaterCheckFailed'),
  };
}

export function isDesktopTauri(): boolean {
  return typeof window !== 'undefined' && Boolean((window as any).__TAURI_INTERNALS__);
}

export async function getCurrentAppVersion(): Promise<string> {
  if (!isDesktopTauri()) {
    return UNKNOWN_APP_VERSION;
  }
  try {
    const { getVersion } = await import('@tauri-apps/api/app');
    return await getVersion();
  } catch (err) {
    console.warn('[SubNova Updater] Failed to read app version:', sanitizeUpdaterError(err));
    return UNKNOWN_APP_VERSION;
  }
}

export async function checkForAppUpdate(silent: boolean): Promise<UpdateCheckResult> {
  if (!isDesktopTauri()) {
    return {
      status: 'unsupported',
      message: translate('updaterDesktopOnly'),
    };
  }

  useUpdaterStore.setState({ isChecking: true, installError: null, installErrorDetail: null });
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
        installErrorDetail: null,
      });
      return { status: 'available', version: update.version };
    }

    useUpdaterStore.setState({ isChecking: false });
    return {
      status: 'up_to_date',
      message: translate('updaterUpToDate'),
    };
  } catch (err) {
    const technicalDetail = sanitizeUpdaterError(err);
    const { code, message } = classifyUpdaterError(technicalDetail, 'check');
    console.warn('[SubNova Updater] Update check failed:', { code, detail: technicalDetail });
    useUpdaterStore.setState({ isChecking: false });
    if (silent) {
      return { status: 'error', errorCode: code, technicalDetail };
    }
    return {
      status: 'error',
      errorCode: code,
      message,
      technicalDetail,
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
    installErrorDetail: null,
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
  } catch (err) {
    const technicalDetail = sanitizeUpdaterError(err);
    const { code, message } = classifyUpdaterError(technicalDetail, 'install');
    console.warn('[SubNova Updater] Update install failed:', { code, detail: technicalDetail });
    useUpdaterStore.setState({
      isInstalling: false,
      installError: message,
      installErrorDetail: technicalDetail,
    });
  }
}

export function dismissUpdateModal(): void {
  if (useUpdaterStore.getState().isInstalling) {
    return;
  }
  useUpdaterStore.setState({ isModalOpen: false });
}
