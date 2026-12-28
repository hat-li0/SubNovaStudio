import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useI18nStore } from '../../store/i18nStore';
import {
  LOCAL_AI_COMMANDS,
  LOCAL_AI_EVENTS,
  type BackendKind,
  type DownloadProgressEvent,
  type EngineStatusEvent,
  type HardwareCapabilities,
  type InstalledModelEntry,
  type ModelRecommendation,
  type TokenTelemetrySnapshot,
} from '../../core/localAiTypes';

export const TAURI_UNAVAILABLE_AR =
  'بيئة سطح المكتب غير متاحة في وضع المعاينة بالمتصفح. شغّل تطبيق SubNova Studio لتفعيل المحرك المحلي.';

export const TAURI_UNAVAILABLE_EN =
  'Desktop runtime is unavailable in browser preview mode. Launch SubNova Studio to enable the local engine.';

function getTauriUnavailableMessage(): string {
  return useI18nStore.getState().locale === 'ar'
    ? TAURI_UNAVAILABLE_AR
    : TAURI_UNAVAILABLE_EN;
}

export class LocalAiUnavailableError extends Error {
  readonly code = 'TAURI_UNAVAILABLE' as const;

  constructor(message?: string) {
    super(message ?? getTauriUnavailableMessage());
    this.name = 'LocalAiUnavailableError';
  }
}

export interface SetupEngineParams {
  modelId: string;
  preferCuda?: boolean;
  backend?: BackendKind;
  ngl?: number;
}

export interface StartEngineParams {
  modelId?: string;
  preferCuda?: boolean;
  backend?: BackendKind;
  ngl?: number;
}

export function isTauriRuntime(): boolean {
  if (typeof window === 'undefined') {
    return false;
  }
  const win = window as unknown as Record<string, unknown>;
  return '__TAURI_INTERNALS__' in win || '__TAURI__' in win;
}

async function invokeLocalAi<T>(
  command: string,
  args?: Record<string, unknown>
): Promise<T> {
  if (!isTauriRuntime()) {
    throw new LocalAiUnavailableError();
  }
  return invoke<T>(command, args);
}

async function listenLocalAi<T>(
  eventName: string,
  handler: (payload: T) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<T>(eventName, (event) => {
    handler(event.payload);
  });
}

export function formatLocalAiError(error: unknown): string {
  if (error instanceof LocalAiUnavailableError) {
    if (
      error.message === TAURI_UNAVAILABLE_AR ||
      error.message === TAURI_UNAVAILABLE_EN
    ) {
      return getTauriUnavailableMessage();
    }
    return error.message;
  }
  if (error instanceof Error && error.message.trim().length > 0) {
    return error.message;
  }
  if (typeof error === 'string' && error.trim().length > 0) {
    return error;
  }
  return useI18nStore.getState().locale === 'ar'
    ? 'حدث خطأ غير متوقع أثناء التواصل مع المحرك المحلي.'
    : 'An unexpected error occurred while communicating with the local engine.';
}

export function probeHardware(): Promise<HardwareCapabilities> {
  return invokeLocalAi<HardwareCapabilities>(LOCAL_AI_COMMANDS.probeHardware);
}

export function getRecommendation(
  selectedModelId?: string | null
): Promise<ModelRecommendation> {
  return invokeLocalAi<ModelRecommendation>(LOCAL_AI_COMMANDS.getRecommendation, {
    selectedModelId: selectedModelId ?? null,
  });
}

export function setupEngineAndModel(
  params: SetupEngineParams
): Promise<EngineStatusEvent | null> {
  return invokeLocalAi<EngineStatusEvent | null>(
    LOCAL_AI_COMMANDS.setupEngineAndModel,
    {
      modelId: params.modelId,
      preferCuda: params.preferCuda ?? false,
      backend: params.backend ?? null,
      ngl: params.ngl ?? null,
    }
  );
}

export function pauseDownload(taskId?: string): Promise<void> {
  return invokeLocalAi<void>(LOCAL_AI_COMMANDS.pauseDownload, {
    taskId: taskId ?? null,
  });
}

export function resumeDownload(taskId?: string): Promise<void> {
  return invokeLocalAi<void>(LOCAL_AI_COMMANDS.resumeDownload, {
    taskId: taskId ?? null,
  });
}

export function cancelDownload(taskId?: string): Promise<void> {
  return invokeLocalAi<void>(LOCAL_AI_COMMANDS.cancelDownload, {
    taskId: taskId ?? null,
  });
}

export function getEngineStatus(): Promise<EngineStatusEvent> {
  return invokeLocalAi<EngineStatusEvent>(LOCAL_AI_COMMANDS.getEngineStatus);
}

export function startEngine(
  params?: StartEngineParams
): Promise<EngineStatusEvent> {
  return invokeLocalAi<EngineStatusEvent>(LOCAL_AI_COMMANDS.startEngine, {
    modelId: params?.modelId ?? null,
    preferCuda: params?.preferCuda ?? false,
    backend: params?.backend ?? null,
    ngl: params?.ngl ?? null,
  });
}

export function stopEngine(): Promise<EngineStatusEvent | null> {
  return invokeLocalAi<EngineStatusEvent | null>(LOCAL_AI_COMMANDS.stopEngine);
}

export function setEmbeddedBackendPref(
  pref: string
): Promise<EngineStatusEvent | null> {
  return invokeLocalAi<EngineStatusEvent | null>('set_embedded_backend_pref', {
    pref,
  });
}

export function onDownloadProgress(
  handler: (payload: DownloadProgressEvent) => void
): Promise<UnlistenFn> {
  return listenLocalAi<DownloadProgressEvent>(
    LOCAL_AI_EVENTS.downloadProgress,
    handler
  );
}

export function onEngineStatus(
  handler: (payload: EngineStatusEvent) => void
): Promise<UnlistenFn> {
  return listenLocalAi<EngineStatusEvent>(LOCAL_AI_EVENTS.engineStatus, handler);
}

export function onEngineNotice(
  handler: (payload: EngineStatusEvent) => void
): Promise<UnlistenFn> {
  return listenLocalAi<EngineStatusEvent>(LOCAL_AI_EVENTS.engineNotice, handler);
}

export function listInstalledModels(): Promise<InstalledModelEntry[]> {
  return invokeLocalAi<InstalledModelEntry[]>(
    LOCAL_AI_COMMANDS.listInstalledModels
  );
}

export function importModel(
  filePath?: string | null
): Promise<InstalledModelEntry | null> {
  return invokeLocalAi<InstalledModelEntry | null>(
    LOCAL_AI_COMMANDS.importModel,
    {
      filePath: filePath ?? null,
    }
  );
}

export function deleteModel(modelId: string): Promise<string> {
  return invokeLocalAi<string>(LOCAL_AI_COMMANDS.deleteModel, {
    modelId,
  });
}

export function selectModel(modelId: string): Promise<EngineStatusEvent> {
  return invokeLocalAi<EngineStatusEvent>(LOCAL_AI_COMMANDS.selectModel, {
    modelId,
  });
}

export function getTokenTelemetry(): Promise<TokenTelemetrySnapshot> {
  return invokeLocalAi<TokenTelemetrySnapshot>(
    LOCAL_AI_COMMANDS.getTokenTelemetry
  );
}

export function resetTokenTelemetry(): Promise<TokenTelemetrySnapshot> {
  return invokeLocalAi<TokenTelemetrySnapshot>(
    LOCAL_AI_COMMANDS.resetTokenTelemetry
  );
}

export function onTokenTelemetry(
  handler: (payload: TokenTelemetrySnapshot) => void
): Promise<UnlistenFn> {
  return listenLocalAi<TokenTelemetrySnapshot>(
    LOCAL_AI_EVENTS.tokenTelemetry,
    handler
  );
}
