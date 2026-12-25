import React, { useState } from 'react';
import { useI18nStore } from '../../store/i18nStore';
import { useProjectStore, GridFilterMode } from '../../store/projectStore';
import { useToastStore } from '../../store/toastStore';
import { CueReviewStatus } from '../../core/types';
import { Search, Replace, Plus, X, Lock, Flag, CheckCircle2, Circle, Navigation } from 'lucide-react';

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
  const addToast = useToastStore((s) => s.addToast);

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
    { status: 'reviewed', label: t('statusReviewed'), Icon: CheckCircle2, cls: 'text-emerald-300 border-emerald-700/60 hover:bg-emerald-950/60' },
    { status: 'flagged', label: t('statusFlagged'), Icon: Flag, cls: 'text-amber-300 border-amber-700/60 hover:bg-amber-950/60' },
    { status: 'locked', label: t('statusLocked'), Icon: Lock, cls: 'text-indigo-300 border-indigo-700/60 hover:bg-indigo-950/60' },
    { status: 'draft', label: t('statusDraft'), Icon: Circle, cls: 'text-slate-300 border-obsidian-border hover:bg-obsidian-hover' },
  ];

  const handleReplaceAll = () => {
    if (!searchTerm.trim()) return;
    applyRegexReplace(searchTerm, replaceTerm, 'translated_text', { useRegex, matchCase });
    addToast('success', t('toolbarReplaceDone'));
  };

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-obsidian-card border-b border-obsidian-border text-xs">
      {/* Filter Pills */}
      <div className="flex items-center gap-1.5 flex-wrap">
        {pills.map((p) => {
          const isActive = filterMode === p.id;
          return (
            <button
              key={p.id}
              type="button"
              onClick={() => setFilterMode(p.id)}
              className={`px-2.5 py-1 rounded-md text-[11px] font-medium flex items-center gap-1.5 transition-colors border ${
                isActive
                  ? 'bg-brand-primary/15 border-brand-primary text-brand-primary font-bold'
                  : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:text-slate-200'
              }`}
            >
              <span>{p.label}</span>
              <span className="font-mono text-[10px] opacity-80 ltr-isolated">{p.count}</span>
            </button>
          );
        })}
      </div>

      {/* Inline Search & Replace + Bulk Status + Add Cue */}
      <div className="flex items-center gap-2 flex-wrap">
        {selectedCueIds.length > 0 && (
          <div className="flex items-center gap-1 pe-1 border-e border-obsidian-border">
            <span className="text-[10px] font-mono text-slate-400 ltr-isolated px-1">
              {selectedCueIds.length}
            </span>
            {bulkStatusActions.map(({ status, label, Icon, cls }) => (
              <button
                key={status}
                type="button"
                onClick={() => setSelectedCuesReviewStatus(status)}
                title={label}
                aria-label={label}
                className={`p-1 rounded border bg-obsidian-canvas transition-colors ${cls}`}
              >
                <Icon className="w-3 h-3" />
              </button>
            ))}
          </div>
        )}
        <div className="flex items-center gap-1.5 bg-obsidian-canvas border border-obsidian-border focus-within:border-brand-primary rounded-md px-2.5 py-1 min-w-0 flex-1 sm:flex-initial">
          <Search className="w-3.5 h-3.5 text-slate-400 shrink-0" />
          <input
            type="search"
            value={searchTerm}
            onChange={(e) => setSearchTerm(e.target.value)}
            placeholder={t('searchPlaceholder')}
            aria-label={t('searchPlaceholder')}
            className="bg-transparent text-xs text-slate-200 outline-none w-full sm:w-44 md:w-52"
          />
          {searchTerm && (
            <>
              <span className="text-[10px] font-mono text-brand-primary ltr-isolated">
                {filteredCount}
              </span>
              <button
                type="button"
                onClick={() => setSearchTerm('')}
                aria-label="Clear search"
                className="text-slate-400 hover:text-white"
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
          className={`p-1.5 rounded-md border transition-colors ${
            showReplace
              ? 'bg-brand-primary/20 border-brand-primary text-brand-primary'
              : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:text-white'
          }`}
          title={t('replaceAll')}
        >
          <Replace className="w-3.5 h-3.5" />
        </button>

        {showReplace && (
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              value={replaceTerm}
              onChange={(e) => setReplaceTerm(e.target.value)}
              placeholder={t('replacePlaceholder')}
              className="bg-obsidian-canvas border border-obsidian-border rounded-md px-2 py-1 text-xs text-slate-200 outline-none focus:border-brand-primary w-32"
            />
            <button
              type="button"
              onClick={() => setUseRegex((v) => !v)}
              title={t('toolbarRegexTitle')}
              className={`px-1.5 py-1 rounded border text-[10px] font-mono ${
                useRegex
                  ? 'bg-brand-primary/20 border-brand-primary text-brand-primary font-bold'
                  : 'bg-obsidian-canvas border-obsidian-border text-slate-400'
              }`}
            >
              .*
            </button>
            <button
              type="button"
              onClick={() => setMatchCase((v) => !v)}
              title={t('toolbarCaseMatchTitle')}
              className={`px-1.5 py-1 rounded border text-[10px] font-mono ${
                matchCase
                  ? 'bg-brand-primary/20 border-brand-primary text-brand-primary font-bold'
                  : 'bg-obsidian-canvas border-obsidian-border text-slate-400'
              }`}
            >
              Aa
            </button>
            <button
              type="button"
              onClick={handleReplaceAll}
              disabled={!searchTerm.trim()}
              className="px-2.5 py-1 rounded-md bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold text-[11px]"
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
          className={`px-2 py-1 rounded-md border text-[11px] font-medium flex items-center gap-1.5 transition-colors ${
            autoFollowPlayhead
              ? 'bg-brand-primary/15 border-brand-primary text-brand-primary'
              : 'bg-obsidian-canvas border-obsidian-border text-slate-400 hover:text-slate-200'
          }`}
        >
          <Navigation className="w-3 h-3" />
          <span>{t('toolbarFollowLabel')}</span>
        </button>

        <button
          type="button"
          onClick={() => addCue(activeCueId ?? undefined)}
          className="px-2.5 py-1 rounded-md bg-obsidian-hover hover:bg-obsidian-subtle border border-obsidian-border text-slate-200 text-[11px] font-medium flex items-center gap-1"
        >
          <Plus className="w-3.5 h-3.5 text-brand-primary" />
          <span>{t('addCue')}</span>
        </button>
      </div>
    </div>
  );
};
