import React, { useMemo, useState } from 'react';
import { useI18nStore } from '../../store/i18nStore';
import { useProjectStore, GridFilterMode } from '../../store/projectStore';
import { useToastStore } from '../../store/toastStore';
import { CueReviewStatus } from '../../core/types';
import { computeCueLabelStats } from '../../core/speakerLabels';
import { Search, Replace, Plus, X, Lock, Flag, CheckCircle2, Circle, Navigation, Users } from 'lucide-react';

interface Props {
  filterMode: GridFilterMode;
  setFilterMode: (mode: GridFilterMode) => void;
  totalCount: number;
  filteredCount: number;
  untranslatedCount: number;
  qaIssuesCount: number;
  signsCount: number;
  flaggedCount: number;
  lockedCount: number;
  autoFollowPlayhead: boolean;
  onToggleAutoFollowPlayhead: () => void;
}

export const SubtitleGridToolbar: React.FC<Props> = ({
  filterMode,
  setFilterMode,
  totalCount,
  filteredCount,
  untranslatedCount,
  qaIssuesCount,
  signsCount,
  flaggedCount,
  lockedCount,
  autoFollowPlayhead,
  onToggleAutoFollowPlayhead,
}) => {
  const t = useI18nStore((s) => s.t);
  const searchTerm = useProjectStore((s) => s.searchTerm);
  const setSearchTerm = useProjectStore((s) => s.setSearchTerm);
  const replaceTerm = useProjectStore((s) => s.replaceTerm);
  const setReplaceTerm = useProjectStore((s) => s.setReplaceTerm);
  const applyRegexReplace = useProjectStore((s) => s.applyRegexReplace);
  const addCue = useProjectStore((s) => s.addCue);
  const activeCueId = useProjectStore((s) => s.activeCueId);
  const selectedCueIds = useProjectStore((s) => s.selectedCueIds);
  const setSelectedCuesReviewStatus = useProjectStore((s) => s.setSelectedCuesReviewStatus);
  const currentProject = useProjectStore((s) => s.currentProject);
  const cues = useProjectStore((s) => s.cues);
  const speakerClassifyProgress = useProjectStore((s) => s.speakerClassifyProgress);
  const openSpeakerReviewModal = useProjectStore((s) => s.openSpeakerReviewModal);
  const addToast = useToastStore((s) => s.addToast);

  const labelStats = useMemo(() => computeCueLabelStats(cues), [cues]);
  const isClassifyRunning = Boolean(
    currentProject &&
      speakerClassifyProgress?.project_id === currentProject.id &&
      (speakerClassifyProgress.status === 'started' || speakerClassifyProgress.status === 'running')
  );
  const needsSpeakerReviewDot = labelStats.labeled > 0 && labelStats.unknown > 0;

  const [showReplace, setShowReplace] = useState(false);
  const [useRegex, setUseRegex] = useState(false);
  const [matchCase, setMatchCase] = useState(false);

  const pills: { id: GridFilterMode; label: string; count: number }[] = [
    { id: 'all', label: t('filterAll'), count: totalCount },
    { id: 'untranslated', label: t('filterUntranslated'), count: untranslatedCount },
    { id: 'qa_issues', label: t('filterQaIssues'), count: qaIssuesCount },
    { id: 'signs', label: t('filterSigns'), count: signsCount },
    { id: 'flagged', label: t('filterFlagged'), count: flaggedCount },
    { id: 'locked', label: t('filterLocked'), count: lockedCount },
  ];

  const bulkStatusActions: { status: CueReviewStatus; label: string; Icon: typeof Circle; cls: string }[] = [
    { status: 'reviewed', label: t('statusReviewed'), Icon: CheckCircle2, cls: 'text-status-success border-status-success/50 hover:bg-status-success/15' },
    { status: 'flagged', label: t('statusFlagged'), Icon: Flag, cls: 'text-status-warning border-status-warning/50 hover:bg-status-warning/15' },
    { status: 'locked', label: t('statusLocked'), Icon: Lock, cls: 'text-accent-primary border-accent-primary/50 hover:bg-accent-soft' },
    { status: 'draft', label: t('statusDraft'), Icon: Circle, cls: 'text-studio-secondary border-studio-border hover:bg-studio-hover hover:text-studio-primary' },
  ];

  const handleReplaceAll = () => {
    if (!searchTerm.trim()) return;
    const result = applyRegexReplace(searchTerm, replaceTerm, 'translated_text', { useRegex, matchCase });
    if (!result.ok) {
      addToast('error', result.error);
      return;
    }
    addToast('success', t('toolbarReplaceDone'));
  };

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-studio-elevated border-b border-studio-border-subtle text-xs min-w-0">
      {/* Filter Pills */}
      <div className="flex items-center gap-1.5 flex-wrap min-w-0">
        {pills.map((p) => {
          const isActive = filterMode === p.id;
          return (
            <button
              key={p.id}
              type="button"
              onClick={() => setFilterMode(p.id)}
              className={`px-2 py-1 rounded-badge text-[11px] font-medium flex items-center gap-1.5 transition-colors border ${
                isActive
                  ? 'bg-accent-soft border-accent-primary text-accent-primary font-semibold'
                  : 'bg-studio-surface border-studio-border-subtle text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
              }`}
            >
              <span>{p.label}</span>
              <span dir="ltr" className="font-mono tabular-nums text-[10px] opacity-85 ltr-isolated">
                {p.count}
              </span>
            </button>
          );
        })}
      </div>

      {/* Inline Search & Replace + Bulk Status + Add Cue */}
      <div className="flex items-center gap-2 flex-wrap min-w-0 w-full sm:w-auto">
        {selectedCueIds.length > 0 && (
          <div className="flex items-center gap-1 pe-1.5 border-e border-studio-border-subtle">
            <span dir="ltr" className="text-[10px] font-mono tabular-nums text-studio-secondary ltr-isolated px-1">
              {selectedCueIds.length}
            </span>
            {bulkStatusActions.map(({ status, label, Icon, cls }) => (
              <button
                key={status}
                type="button"
                onClick={() => setSelectedCuesReviewStatus(status)}
                title={label}
                aria-label={label}
                className={`p-1 rounded-control border bg-studio-surface transition-colors ${cls}`}
              >
                <Icon className="w-3 h-3" />
              </button>
            ))}
          </div>
        )}
        <div className="flex items-center gap-1.5 bg-studio-surface border border-studio-border focus-within:border-accent-primary rounded-control px-2.5 py-1 min-w-0 flex-1 sm:flex-initial">
          <Search className="w-3.5 h-3.5 text-studio-secondary shrink-0" />
          <input
            type="search"
            value={searchTerm}
            onChange={(e) => setSearchTerm(e.target.value)}
            placeholder={t('searchPlaceholder')}
            aria-label={t('searchPlaceholder')}
            className="bg-transparent text-xs text-studio-primary placeholder:text-studio-muted outline-none w-full sm:w-44 md:w-52 min-w-0"
          />
          {searchTerm && (
            <>
              <span dir="ltr" className="text-[10px] font-mono tabular-nums text-accent-primary ltr-isolated">
                {filteredCount}
              </span>
              <button
                type="button"
                onClick={() => setSearchTerm('')}
                aria-label={t('clearSearchAria')}
                className="text-studio-secondary hover:text-studio-primary"
              >
                <X className="w-3 h-3" />
              </button>
            </>
          )}
        </div>

        <button
          type="button"
          onClick={() => setShowReplace(!showReplace)}
          aria-label={t('replaceAll')}
          className={`p-1.5 rounded-control border transition-colors ${
            showReplace
              ? 'bg-accent-soft border-accent-primary text-accent-primary'
              : 'bg-studio-surface border-studio-border text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
          }`}
          title={t('replaceAll')}
        >
          <Replace className="w-3.5 h-3.5" />
        </button>

        {showReplace && (
          <div className="flex items-center gap-1.5 flex-wrap min-w-0">
            <input
              type="text"
              value={replaceTerm}
              onChange={(e) => setReplaceTerm(e.target.value)}
              placeholder={t('replacePlaceholder')}
              className="bg-studio-surface border border-studio-border rounded-control px-2 py-1 text-xs text-studio-primary placeholder:text-studio-muted outline-none focus:border-accent-primary w-28 sm:w-32 min-w-0"
            />
            <button
              type="button"
              onClick={() => setUseRegex((v) => !v)}
              title={t('toolbarRegexTitle')}
              className={`px-1.5 py-1 rounded-control border text-[10px] font-mono ${
                useRegex
                  ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                  : 'bg-studio-surface border-studio-border text-studio-secondary hover:text-studio-primary'
              }`}
            >
              .*
            </button>
            <button
              type="button"
              onClick={() => setMatchCase((v) => !v)}
              title={t('toolbarCaseMatchTitle')}
              className={`px-1.5 py-1 rounded-control border text-[10px] font-mono ${
                matchCase
                  ? 'bg-accent-soft border-accent-primary text-accent-primary font-bold'
                  : 'bg-studio-surface border-studio-border text-studio-secondary hover:text-studio-primary'
              }`}
            >
              Aa
            </button>
            <button
              type="button"
              onClick={handleReplaceAll}
              disabled={!searchTerm.trim()}
              className="px-2.5 py-1 rounded-control bg-accent-primary hover:bg-accent-hover disabled:opacity-40 text-accent-ink font-bold text-[11px] transition-colors"
            >
              {t('replaceAll')}
            </button>
          </div>
        )}

        <button
          type="button"
          onClick={onToggleAutoFollowPlayhead}
          aria-pressed={autoFollowPlayhead}
          title={
            autoFollowPlayhead
              ? t('toolbarFollowDisableTitle')
              : t('toolbarFollowEnableTitle')
          }
          className={`px-2 py-1 rounded-control border text-[11px] font-medium flex items-center gap-1.5 transition-colors ${
            autoFollowPlayhead
              ? 'bg-accent-soft border-accent-primary text-accent-primary'
              : 'bg-studio-surface border-studio-border text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
          }`}
        >
          <Navigation className="w-3 h-3" />
          <span>{t('toolbarFollowLabel')}</span>
        </button>

        <button
          type="button"
          disabled={!currentProject}
          onClick={() => openSpeakerReviewModal('all')}
          title={t('toolbarSpeakersTooltip')}
          className={`px-2 py-1 rounded-control border text-[11px] font-medium flex items-center gap-1.5 transition-colors disabled:opacity-45 ${
            isClassifyRunning
              ? 'bg-accent-soft border-accent-primary text-accent-primary'
              : labelStats.labeled > 0
                ? 'bg-studio-surface border-accent-primary/40 text-studio-primary hover:bg-studio-hover'
                : 'bg-studio-surface border-studio-border text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
          }`}
        >
          <Users className="w-3 h-3 text-accent-primary shrink-0" />
          <span>{t('toolbarSpeakersBtn')}</span>
          {labelStats.labeled > 0 && (
            <span
              dir="ltr"
              className="px-1 py-0.5 rounded-badge bg-studio-elevated font-mono tabular-nums text-[10px] leading-none text-accent-primary ltr-isolated"
            >
              {labelStats.labeled}/{labelStats.total}
            </span>
          )}
          {isClassifyRunning ? (
            <span className="w-1.5 h-1.5 rounded-full bg-accent-primary animate-pulse shrink-0" />
          ) : needsSpeakerReviewDot ? (
            <span className="w-1.5 h-1.5 rounded-full bg-status-warning shrink-0" />
          ) : null}
        </button>

        <button
          type="button"
          onClick={() => addCue(activeCueId ?? undefined)}
          className="px-2.5 py-1 rounded-control bg-studio-surface hover:bg-studio-hover border border-studio-border text-studio-primary text-[11px] font-medium flex items-center gap-1 transition-colors"
        >
          <Plus className="w-3.5 h-3.5 text-accent-primary" />
          <span>{t('addCue')}</span>
        </button>
      </div>
    </div>
  );
};
