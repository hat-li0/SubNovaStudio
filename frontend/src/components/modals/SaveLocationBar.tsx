import React from 'react';
import { Folder, FolderOpen } from 'lucide-react';
import { useI18nStore } from '../../store/i18nStore';
import type { TranslationKey } from '../../core/locales';

export type SaveLocationStatus = 'source' | 'readonly' | 'custom' | 'missing';

interface Props {
  destinationDir: string;
  outputFilename: string;
  locationStatus?: SaveLocationStatus;
  onBrowseFolder: () => void;
}

const STATUS_BADGE: Record<SaveLocationStatus, { labelKey: TranslationKey; badgeClass: string }> = {
  source: {
    labelKey: 'saveLocSameFolder',
    badgeClass: 'bg-emerald-950/80 text-emerald-300 border-emerald-800/40',
  },
  readonly: {
    labelKey: 'saveLocReadOnly',
    badgeClass: 'bg-amber-950/80 text-amber-300 border-amber-700/50',
  },
  custom: {
    labelKey: 'saveLocCustomFolder',
    badgeClass: 'bg-indigo-950/80 text-indigo-300 border-indigo-700/50',
  },
  missing: {
    labelKey: 'saveLocSelectFolder',
    badgeClass: 'bg-rose-950/80 text-rose-300 border-rose-800/50',
  },
};

export const SaveLocationBar: React.FC<Props> = ({
  destinationDir,
  outputFilename,
  locationStatus,
  onBrowseFolder,
}) => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const hasDir = Boolean(destinationDir && destinationDir !== 'null' && destinationDir !== 'undefined');
  const status: SaveLocationStatus = locationStatus ?? (hasDir ? 'source' : 'missing');
  const badge = STATUS_BADGE[status];
  return (
    <div className="bg-studio-canvas p-3 rounded-panel border border-studio-border flex flex-col gap-2">
      <div className="flex items-center justify-between">
        <span className="text-[11px] font-semibold text-studio-primary flex items-center gap-1.5">
          <Folder className="w-3.5 h-3.5 text-accent-primary" />
          <span>{t('saveLocTitleLabel')}</span>
        </span>
        <button
          onClick={onBrowseFolder}
          className="px-2.5 py-1 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-accent-primary text-[11px] font-medium flex items-center gap-1.5 transition-colors"
        >
          <FolderOpen className="w-3.5 h-3.5" />
          <span>{t('saveLocChangeBtn')}</span>
        </button>
      </div>
      <div
        className="font-mono text-[11px] text-status-success bg-studio-surface px-2.5 py-1.5 rounded-control border border-studio-border flex items-center justify-between"
        title={hasDir ? destinationDir : t('saveLocSelectTitle')}
      >
        <span className={`truncate ${hasDir ? 'ltr-isolated' : 'text-status-warning font-sans'}`} dir={hasDir ? 'ltr' : dir}>
          {hasDir ? destinationDir : t('saveLocMissingDirWarn')}
        </span>
        <span className={`text-[10px] px-1.5 py-0.5 rounded-badge border shrink-0 ms-2 ${badge.badgeClass}`}>
          {t(badge.labelKey)}
        </span>
      </div>
      {status === 'readonly' && (
        <p className="text-[10px] text-status-warning leading-relaxed">
          {t('saveLocReadOnlyWarn')}
        </p>
      )}
      <div className="flex items-center justify-between text-[11px] pt-1 border-t border-obsidian-border/60">
        <span className="text-studio-secondary">{t('saveLocFileOutputName')}</span>
        <span
          dir="ltr"
          className="ltr-isolated font-mono text-indigo-400 font-semibold truncate max-w-[280px]"
          title={outputFilename}
        >
          {outputFilename}
        </span>
      </div>
    </div>
  );
};
