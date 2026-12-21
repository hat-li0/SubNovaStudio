export const SUPPORT_LINKS = {
  kofi: 'https://ko-fi.com/hatli0',
  creatorsSa: 'https://creators.sa/hat-li',
  github: 'https://github.com/hat-li0/SubNovaStudio',
  githubReleases: 'https://github.com/hat-li0/SubNovaStudio/releases',
} as const;

export type ApprovedExternalUrl = (typeof SUPPORT_LINKS)[keyof typeof SUPPORT_LINKS];

interface TauriInvokeBridge {
  invoke: <T = unknown>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
}

function getTauriBridge(): TauriInvokeBridge | null {
  if (typeof window === 'undefined') return null;
  const internals = (window as unknown as { __TAURI_INTERNALS__?: TauriInvokeBridge }).__TAURI_INTERNALS__;
  return internals && typeof internals.invoke === 'function' ? internals : null;
}

export async function openExternalLink(url: ApprovedExternalUrl): Promise<boolean> {
  const tauri = getTauriBridge();
  if (tauri) {
    try {
      await tauri.invoke<void>('open_external_url', { url });
      return true;
    } catch {
      return false;
    }
  }
  if (typeof window !== 'undefined') {
    const opened = window.open(url, '_blank', 'noopener,noreferrer');
    return opened !== null;
  }
  return false;
}
