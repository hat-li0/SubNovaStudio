import React from 'react';
import { ScannedFileItem, BatchEpisode } from '../../core/batchTypes';
import { formatUserError } from '../../core/errorFormatter';
import { useI18nStore } from '../../store/i18nStore';
import {
  CheckCircle2,
  AlertCircle,
  Loader2,
  Clock,
  Film,
  FileText,
  ArrowUp,
  ArrowDown,
  Trash2,
  ShieldCheck,
  AlertTriangle,
  ExternalLink,
} from 'lucide-react';

interface Props {
  item: ScannedFileItem;
  index: number;
  total: number;
  isSelected: boolean;
  selectedTrack?: number;
  episodeStatus?: BatchEpisode;
  onToggleSelect: () => void;
  onTrackChange: (trackIndex: number) => void;
  onMoveUp: () => void;
  onMoveDown: () => void;
  onRemove: () => void;
  onRetryRemaining?: () => void;
  onOpenInEditor?: () => void;
  disabled?: boolean;
  retryDisabled?: boolean;
}

const isBitmapTrack = (track: any): boolean => {
  if (track.is_bitmap) return true;
  const codec = (track.codec_name || '').toLowerCase();
  return (
    codec.includes('pgs') ||
    codec.includes('dvd') ||
    codec.includes('vobsub') ||
    codec.includes('xsub') ||
    codec.includes('dvb')
  );
};

export const BatchEpisodeRow: React.FC<Props> = ({
  item,
  index,
  total,
  isSelected,
  selectedTrack,
  episodeStatus,
  onToggleSelect,
  onTrackChange,
  onMoveUp,
  onMoveDown,
  onRemove,
  onRetryRemaining,
  onOpenInEditor,
  disabled = false,
  retryDisabled,
}) => {
  const t = useI18nStore((s) => s.t);
  const isRetryDisabled = retryDisabled ?? disabled;
  const isVideo = item.file_type === 'video';
  const defaultTrack = item.tracks.find((t) => !isBitmapTrack(t))?.index ?? item.tracks[0]?.index;

  const getStatusBadge = () => {
    if (!episodeStatus) {
      return (
        <span className="px-2 py-0.5 rounded text-[11px] bg-obsidian-hover text-studio-secondary font-mono">
          {t('epStatusReady')}
        </span>
      );
    }

    switch (episodeStatus.status) {
      case 'extracting':
        return (
          <span className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-amber-950/60 border border-amber-700/40 text-amber-300">
            <Loader2 className="w-3 h-3 animate-spin" />
            {t('epStatusExtracting')}
          </span>
        );
      case 'translating':
        return (
          <span className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-cyan-950/60 border border-signal-cyan/40 text-signal-cyan">
            <Loader2 className="w-3 h-3 animate-spin" />
            <span className="ltr-isolated font-mono">
              {episodeStatus.completed_cues}/{episodeStatus.total_cues}
            </span>
          </span>
        );
      case 'muxing':
        return (
          <span className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-amber-950/60 border border-brand-primary/40 text-brand-primary">
            <Loader2 className="w-3 h-3 animate-spin" />
            {t('epStatusMuxing')}
          </span>
        );
      case 'completed':
        return (
          <span className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-emerald-950/60 border border-emerald-700/40 text-emerald-400">
            <CheckCircle2 className="w-3 h-3" />
            {t('epStatusCompleted')}
          </span>
        );
      case 'skipped':
        return (
          <span
            className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-amber-950/60 border border-amber-700/40 text-amber-300"
            title={episodeStatus.error_message ? formatUserError(episodeStatus.error_message) : t('epStatusSkippedTitle')}
          >
            <AlertCircle className="w-3 h-3" />
            {t('epStatusSkipped')}
          </span>
        );
      case 'failed':
        return (
          <span
            className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-rose-950/60 border border-rose-700/40 text-rose-300"
            title={episodeStatus.error_message ? formatUserError(episodeStatus.error_message) : t('epStatusFailedTitle')}
          >
            <AlertCircle className="w-3 h-3" />
            {t('epStatusFailed')}
          </span>
        );
      default:
        return (
          <span className="flex items-center gap-1 px-2 py-0.5 rounded text-[11px] bg-obsidian-hover text-studio-secondary">
            <Clock className="w-3 h-3" />
            {t('epStatusPending')}
          </span>
        );
    }
  };

  return (
    <div
      onClick={() => !disabled && onToggleSelect()}
      className={`px-3 py-2 rounded-lg border flex items-center justify-between gap-3 text-xs transition-colors cursor-pointer ${
        isSelected
          ? 'bg-obsidian-card border-brand-primary/40 hover:border-brand-primary/70'
          : 'bg-obsidian-canvas border-obsidian-border opacity-60 hover:opacity-100'
      }`}
    >
      <div className="flex items-center gap-2.5 min-w-0">
        <span className="w-5 text-center font-mono text-[10px] text-studio-muted ltr-isolated">
          {index + 1}
        </span>
        <input
          type="checkbox"
          checked={isSelected}
          disabled={disabled}
          aria-label={t('batchSelectEpisodeAria', { name: item.filename })}
          onClick={(e) => e.stopPropagation()}
          onChange={(e) => {
            e.stopPropagation();
            onToggleSelect();
          }}
          className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary cursor-pointer"
        />
        {isVideo ? (
          <Film className="w-4 h-4 text-brand-primary shrink-0" />
        ) : (
          <FileText className="w-4 h-4 text-emerald-400 shrink-0" />
        )}
        <div className="flex flex-col min-w-0">
          <span className="font-medium text-studio-primary truncate ltr-isolated text-start">
            {item.filename}
          </span>
          {item.size_bytes > 0 && (
            <span className="text-[10px] text-studio-muted font-mono ltr-isolated">
              {(item.size_bytes / (1024 * 1024)).toFixed(1)} MB
            </span>
          )}
          {(episodeStatus?.status === 'failed' || episodeStatus?.status === 'skipped') && (
            <div className="mt-1 flex flex-wrap items-center gap-2 text-[10px] text-amber-300/95">
              {episodeStatus.total_cues > 0 && (
                <span className="font-mono ltr-isolated text-studio-secondary">
                  {t('epProgressTranslated', {
                    done: episodeStatus.completed_cues,
                    total: episodeStatus.total_cues,
                    left: Math.max(0, episodeStatus.total_cues - episodeStatus.completed_cues),
                  })}
                </span>
              )}
              {episodeStatus.error_message && (() => {
                const formattedErr = formatUserError(episodeStatus.error_message);
                return (
                  <span className="text-rose-300 truncate max-w-[380px]" title={formattedErr}>
                    {t('epFailureReason', { reason: formattedErr })}
                  </span>
                );
              })()}
              {!isRetryDisabled && onRetryRemaining && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onRetryRemaining();
                  }}
                  className="px-1.5 py-0.5 rounded bg-amber-950/80 hover:bg-amber-900 border border-amber-700/60 text-status-warning font-semibold"
                >
                  {t('epRetryRemaining')}
                </button>
              )}
            </div>
          )}
        </div>
      </div>

      <div className="flex items-center gap-2 shrink-0" onClick={(e) => e.stopPropagation()}>
        {isVideo && item.tracks.length > 0 && (
          <select
            value={selectedTrack ?? defaultTrack}
            onChange={(e) => onTrackChange(Number(e.target.value))}
            disabled={disabled}
            aria-label={t('batchSubTrackAria')}
            className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-secondary outline-none cursor-pointer max-w-[200px]"
          >
            {item.tracks.map((t) => {
              const isBm = isBitmapTrack(t);
              return (
                <option key={t.index} value={t.index} disabled={isBm}>
                  #{t.index} {t.language?.toUpperCase() || 'UND'} {t.title ? `(${t.title})` : ''} [{t.codec_name}]
                </option>
              );
            })}
          </select>
        )}

        {!disabled && (
          <div className="flex items-center gap-0.5">
            <button
              type="button"
              onClick={onMoveUp}
              disabled={index === 0}
              aria-label={t('batchMoveUpAria')}
              className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary disabled:opacity-25"
            >
              <ArrowUp className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={onMoveDown}
              disabled={index === total - 1}
              aria-label={t('batchMoveDownAria')}
              className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-studio-primary disabled:opacity-25"
            >
              <ArrowDown className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={onRemove}
              aria-label={t('batchRemoveQueueAria')}
              className="p-1 rounded hover:bg-rose-950/60 text-studio-muted hover:text-rose-400"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        {getStatusBadge()}
        {episodeStatus?.qa_summary && (() => {
          const qa = episodeStatus.qa_summary;
          const issuesText = (qa.top_issues || []).map(([k, v]) => `${k}: ${v}`).join(' • ');
          const tooltip = [
            t('epQaErrorsLabel', { count: qa.error_count }),
            t('epQaWarningsLabel', { count: qa.warning_count }),
            qa.auto_fix_applied ? t('epQaAutoFixLabel', { count: qa.auto_fixes_count || 0 }) : '',
            issuesText,
          ].filter(Boolean).join(' | ');
          const badgeCls =
            qa.error_count > 0
              ? 'bg-rose-950/70 border-rose-700/60 text-rose-300'
              : qa.warning_count > 0
              ? 'bg-amber-950/70 border-amber-700/60 text-amber-300'
              : 'bg-emerald-950/70 border-emerald-700/60 text-emerald-300';
          const Icon = qa.error_count > 0 ? AlertCircle : qa.warning_count > 0 ? AlertTriangle : ShieldCheck;
          const label =
            qa.error_count > 0
              ? t('epQaErrorBadge', { count: qa.error_count })
              : qa.warning_count > 0
              ? t('epQaWarningBadge', { count: qa.warning_count })
              : t('epQaCleanBadge');
          return (
            <span
              title={tooltip}
              className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded border text-[10px] font-semibold whitespace-nowrap ${badgeCls}`}
            >
              <Icon className="w-3 h-3" />
              <span>{label}</span>
            </span>
          );
        })()}
        {onOpenInEditor && (episodeStatus?.project_id || episodeStatus?.output_sub_path) && (
          <button
            type="button"
            onClick={onOpenInEditor}
            title={t('epOpenEditorTitle')}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-indigo-950/80 hover:bg-indigo-900 border border-indigo-700/60 text-accent-indigo text-[10px] font-semibold whitespace-nowrap"
          >
            <ExternalLink className="w-3 h-3" />
            <span>{t('epOpenEditorLabel')}</span>
          </button>
        )}
      </div>
    </div>
  );
};
