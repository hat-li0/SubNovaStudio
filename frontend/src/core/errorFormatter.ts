import { translate } from '../store/i18nStore';

export function formatUserError(err: unknown): string {
  const anyErr = err as { message?: string; code?: string; status?: number } | null | undefined;
  const rawMessage =
    err instanceof Error
      ? err.message
      : typeof err === 'string'
      ? err
      : typeof anyErr?.message === 'string'
      ? anyErr.message
      : '';
  const code = anyErr?.code;
  const status = anyErr?.status;

  if (code === 'mux_cancelled' || status === 499) {
    return translate('errMuxCancelled');
  }
  if (code === 'permission_denied' || status === 403 || /permission|access denied|eacces|eperm/i.test(rawMessage)) {
    return translate('errWritePermission');
  }
  if (code === 'destination_required' || status === 409) {
    return translate('errMissingSaveDir');
  }
  if (code === 'request_cancelled' || code === 'cancelled' || /request cancelled|operation cancelled|task cancelled|تم الإلغاء/i.test(rawMessage)) {
    return translate('errRequestCancelled');
  }
  if (/timed out|timeout/i.test(rawMessage)) {
    return translate('errTimeout');
  }
  if (/failed to fetch|networkerror|econnrefused|err_connection_refused|load failed/i.test(rawMessage)) {
    return translate('errLocalServerConn');
  }
  if (/401|unauthorized|api token|invalid_api_key|require authentication/i.test(rawMessage)) {
    return translate('errLmStudioAuth');
  }
  if (/ollama|lmstudio|11434|1234|connection refused/i.test(rawMessage)) {
    return translate('errLocalModelUnreachable');
  }
  if (/413|too large|payload|file size/i.test(rawMessage)) {
    return translate('errFileTooLarge');
  }
  if (/ffmpeg|ffprobe|codec|mux/i.test(rawMessage)) {
    return translate('errFfmpegFailed');
  }
  const qaMatch =
    rawMessage.match(/بوابة الجودة أوقفت الدمج:\s*(\d+)\s*خطأ،\s*(\d+)\s*تنبيه/) ||
    rawMessage.match(/QA gate paused muxing:\s*(\d+)\s*errors?,\s*(\d+)\s*warnings?/i);
  if (qaMatch) {
    return translate('errQaGatePaused', { errors: qaMatch[1], warnings: qaMatch[2] });
  }
  if (/[\u0600-\u06FF]/.test(rawMessage)) {
    return rawMessage;
  }
  return rawMessage ? translate('errUnexpectedWithDetails', { message: rawMessage }) : translate('errUnexpected');
}
