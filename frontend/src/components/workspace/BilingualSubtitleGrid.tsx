import React, { useRef, useEffect, useState, useMemo, useCallback, useDeferredValue } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useSettingsStore } from '../../store/settingsStore';
import { useI18nStore } from '../../store/i18nStore';
import { useWorksStore } from '../../store/worksStore';
import { isUntranslatedCue } from '../../core/translationStatus';
import {
  getLanguageDirection,
  getLanguageLabel,
  isArabicLanguage,
  isAutoLanguage,
  isRtlLanguage,
  TextDirection,
} from '../../core/languages';
import { SubtitleCue, QAWarning, WorkCharacter } from '../../core/types';
import { Clock, Sparkles, FolderOpen, Plus } from 'lucide-react';
import { SubtitleGridRow } from './SubtitleGridRow';
import { SubtitleGridToolbar } from './SubtitleGridToolbar';
import { CueAlternativesPopover } from './CueAlternativesPopover';
import { useToastStore } from '../../store/toastStore';

const EMPTY_WARNINGS: QAWarning[] = [];
const EMPTY_CHARACTERS: WorkCharacter[] = [];
const SIGN_CUE_RE = /\\an[789]|\\pos\(|\\move\(/;

export function findCueIndexByTimeMs(sortedCues: SubtitleCue[], timeMs: number): number {
  let lo = 0;
  let hi = sortedCues.length - 1;
  let candidate = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const cue = sortedCues[mid];
    if (timeMs >= cue.start_ms && timeMs <= cue.end_ms) {
      return mid;
    }
    if (cue.start_ms <= timeMs) {
      candidate = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return candidate;
}

interface CueStatFlags {
  untranslated: boolean;
  isSign: boolean;
}

interface IncrementalStatsCache {
  cues: SubtitleCue[];
  glossary: typeof EMPTY_CHARACTERS | unknown;
  skipSongs: boolean;
  skipSigns: boolean;
  sourceLang: string;
  targetLang: string;
  flags: Map<number, CueStatFlags>;
  untranslatedIds: Set<number>;
  signIds: Set<number>;
  untranslated: number;
  signs: number;
  flagged: number;
  locked: number;
}

interface Props {
  onOpenProjectsHub?: () => void;
}

export const BilingualSubtitleGrid: React.FC<Props> = ({ onOpenProjectsHub }) => {
  const parentRef = useRef<HTMLDivElement>(null);
  const currentProject = useProjectStore((s) => s.currentProject);
  const detectedSourceLang = useProjectStore((s) => s.detectedSourceLang);
  const cues = useProjectStore((s) => s.cues);
  const filterMode = useProjectStore((s) => s.gridFilterMode);
  const setFilterMode = useProjectStore((s) => s.setGridFilterMode);
  const config = useSettingsStore((s) => s.config);
  const activeCueId = useProjectStore((s) => s.activeCueId);
  const selectedCueIds = useProjectStore((s) => s.selectedCueIds);
  const activeTranslatingCueIds = useProjectStore((s) => s.activeTranslatingCueIds);
  const qaWarnings = useProjectStore((s) => s.qaWarnings);
  const searchTerm = useProjectStore((s) => s.searchTerm);
  const toggleSelectCue = useProjectStore((s) => s.toggleSelectCue);
  const selectAllCues = useProjectStore((s) => s.selectAllCues);
  const clearSelection = useProjectStore((s) => s.clearSelection);
  const updateCue = useProjectStore((s) => s.updateCue);
  const setActiveCueId = useProjectStore((s) => s.setActiveCueId);
  const addCue = useProjectStore((s) => s.addCue);

  const seekTo = usePlayerStore((s) => s.seekTo);
  const arabicFont = usePlayerStore((s) => s.arabicFont);
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);
  const linkedWork = useWorksStore((s) => s.linkedWork);
  const workCharacters = useMemo(() => linkedWork?.characters || EMPTY_CHARACTERS, [linkedWork]);

  const [autoFollowLive, setAutoFollowLive] = useState(true);
  const [autoFollowPlayhead, setAutoFollowPlayhead] = useState(true);
  const [userIsScrolling, setUserIsScrolling] = useState(false);
  const [autoEditCueId, setAutoEditCueId] = useState<number | null>(null);
  const [altPopover, setAltPopover] = useState<{ cueId: number; anchorRect: DOMRect } | null>(null);
  const scrollTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const handleToggleAutoFollowPlayhead = useCallback(() => {
    setAutoFollowPlayhead((prev) => {
      const next = !prev;
      if (next) setUserIsScrolling(false);
      return next;
    });
  }, []);

  const handleConsumeAutoEdit = useCallback((cueId: number) => {
    setAutoEditCueId((prev) => (prev === cueId ? null : prev));
  }, []);

  useEffect(() => {
    return () => {
      if (scrollTimeoutRef.current) clearTimeout(scrollTimeoutRef.current);
    };
  }, []);

  const handleUserScroll = useCallback(() => {
    setUserIsScrolling(true);
    if (scrollTimeoutRef.current) clearTimeout(scrollTimeoutRef.current);
    scrollTimeoutRef.current = setTimeout(() => {
      setUserIsScrolling(false);
    }, 4000);
  }, []);

  const warningsByCueId = useMemo(() => {
    const map = new Map<number, QAWarning[]>();
    for (const w of qaWarnings) {
      const list = map.get(w.cue_id) || [];
      list.push(w);
      map.set(w.cue_id, list);
    }
    return map;
  }, [qaWarnings]);

  const isSignCue = useCallback((c: SubtitleCue) => {
    return (
      SIGN_CUE_RE.test(c.text) ||
      SIGN_CUE_RE.test(c.raw_tags || '') ||
      Boolean(c.style && c.style !== 'Default' && c.style !== 'SubNova_Source')
    );
  }, []);

  const skipSongs = config.skip_songs ?? true;
  const skipSigns = Boolean(config.skip_signs);
  const rawSourceLang = currentProject?.source_lang || config.source_lang || 'English';
  const effectiveSourceLang =
    isAutoLanguage(rawSourceLang) && detectedSourceLang ? detectedSourceLang : rawSourceLang;
  const sourceLang = isAutoLanguage(effectiveSourceLang) ? 'English' : effectiveSourceLang;
  const targetLang = currentProject?.target_lang || config.target_lang || 'Arabic';
  const sourceDir: TextDirection = getLanguageDirection(sourceLang);
  const targetDir: TextDirection = getLanguageDirection(targetLang);
  const sourceUsesArabicFont = isArabicLanguage(sourceLang) || isRtlLanguage(sourceLang);
  const targetUsesArabicFont = isArabicLanguage(targetLang) || isRtlLanguage(targetLang);
  const sourceHeaderLabel = getLanguageLabel(effectiveSourceLang, locale);
  const targetHeaderLabel = getLanguageLabel(targetLang, locale);
  const glossary = currentProject?.glossary;

  const statsCacheRef = useRef<IncrementalStatsCache | null>(null);

  const { counts, untranslatedIds, signIds, cueById } = useMemo(() => {
    const prev = statsCacheRef.current;
    const canIncremental =
      prev !== null &&
      prev.cues.length === cues.length &&
      prev.glossary === glossary &&
      prev.skipSongs === skipSongs &&
      prev.skipSigns === skipSigns &&
      prev.sourceLang === sourceLang &&
      prev.targetLang === targetLang;

    let untranslated = 0;
    let signs = 0;
    let flagged = 0;
    let locked = 0;
    let untranslatedSet: Set<number>;
    let signSet: Set<number>;
    let flagsMap: Map<number, CueStatFlags>;

    if (canIncremental && prev) {
      untranslated = prev.untranslated;
      signs = prev.signs;
      flagged = prev.flagged;
      locked = prev.locked;
      untranslatedSet = new Set(prev.untranslatedIds);
      signSet = new Set(prev.signIds);
      flagsMap = new Map(prev.flags);

      for (let i = 0; i < cues.length; i++) {
        const nextCue = cues[i];
        const prevCue = prev.cues[i];
        if (nextCue === prevCue) continue;

        const oldFlags = flagsMap.get(prevCue.id);
        if (oldFlags) {
          if (oldFlags.untranslated) {
            untranslated--;
            untranslatedSet.delete(prevCue.id);
          }
          if (oldFlags.isSign) {
            signs--;
            signSet.delete(prevCue.id);
          }
        }
        if (prevCue.review_status === 'flagged') flagged--;
        if (prevCue.review_status === 'locked') locked--;

        const isUntr = isUntranslatedCue(nextCue, glossary, skipSongs, skipSigns, targetLang, sourceLang);
        const isSign = isSignCue(nextCue);
        flagsMap.set(nextCue.id, { untranslated: isUntr, isSign });
        if (isUntr) {
          untranslated++;
          untranslatedSet.add(nextCue.id);
        }
        if (isSign) {
          signs++;
          signSet.add(nextCue.id);
        }
        if (nextCue.review_status === 'flagged') flagged++;
        if (nextCue.review_status === 'locked') locked++;
      }
    } else {
      untranslatedSet = new Set<number>();
      signSet = new Set<number>();
      flagsMap = new Map<number, CueStatFlags>();
      for (let i = 0; i < cues.length; i++) {
        const c = cues[i];
        const isUntr = isUntranslatedCue(c, glossary, skipSongs, skipSigns, targetLang, sourceLang);
        const isSign = isSignCue(c);
        flagsMap.set(c.id, { untranslated: isUntr, isSign });
        if (isUntr) {
          untranslated++;
          untranslatedSet.add(c.id);
        }
        if (isSign) {
          signs++;
          signSet.add(c.id);
        }
        if (c.review_status === 'flagged') flagged++;
        if (c.review_status === 'locked') locked++;
      }
    }

    statsCacheRef.current = {
      cues,
      glossary,
      skipSongs,
      skipSigns,
      sourceLang,
      targetLang,
      flags: flagsMap,
      untranslatedIds: untranslatedSet,
      signIds: signSet,
      untranslated,
      signs,
      flagged,
      locked,
    };

    const byId = new Map<number, SubtitleCue>();
    for (let i = 0; i < cues.length; i++) {
      byId.set(cues[i].id, cues[i]);
    }

    let qaIssues = 0;
    if (warningsByCueId.size > 0) {
      for (const cid of warningsByCueId.keys()) {
        if (byId.has(cid)) qaIssues++;
      }
    }

    return {
      counts: { untranslated, qaIssues, signs, flagged, locked },
      untranslatedIds: untranslatedSet,
      signIds: signSet,
      cueById: byId,
    };
  }, [cues, warningsByCueId, isSignCue, glossary, skipSongs, skipSigns, sourceLang, targetLang]);

  const deferredSearchTerm = useDeferredValue(searchTerm);

  const filteredCues = useMemo(() => {
    const q = deferredSearchTerm.trim().toLowerCase();
    if (filterMode === 'all' && !q) {
      return cues;
    }
    return cues.filter((c) => {
      if (filterMode === 'untranslated' && !untranslatedIds.has(c.id)) return false;
      if (filterMode === 'qa_issues' && !warningsByCueId.has(c.id)) return false;
      if (filterMode === 'signs' && !signIds.has(c.id)) return false;
      if (filterMode === 'flagged' && c.review_status !== 'flagged') return false;
      if (filterMode === 'locked' && c.review_status !== 'locked') return false;
      if (q) {
        const inSrc = (c.text || '').toLowerCase().includes(q);
        const inTr = (c.translated_text || '').toLowerCase().includes(q);
        const inSpk = (c.speaker || '').toLowerCase().includes(q);
        return inSrc || inTr || inSpk;
      }
      return true;
    });
  }, [cues, filterMode, deferredSearchTerm, warningsByCueId, untranslatedIds, signIds]);

  const filteredIndexById = useMemo(() => {
    const map = new Map<number, number>();
    for (let i = 0; i < filteredCues.length; i++) {
      map.set(filteredCues[i].id, i);
    }
    return map;
  }, [filteredCues]);

  const rowVirtualizer = useVirtualizer({
    count: filteredCues.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => 84,
    overscan: 10,
    getItemKey: (index) => filteredCues[index]?.id ?? index,
  });

  const virtualizerRef = useRef(rowVirtualizer);
  virtualizerRef.current = rowVirtualizer;
  const filteredCuesRef = useRef(filteredCues);
  filteredCuesRef.current = filteredCues;

  const measureRowElement = useCallback((el: HTMLDivElement | null) => {
    if (el) virtualizerRef.current.measureElement(el);
  }, []);

  useEffect(() => {
    if (!autoFollowPlayhead || userIsScrolling || activeCueId === null || activeTranslatingCueIds.length > 0) return;
    let index = filteredIndexById.get(activeCueId);
    if (index === undefined) {
      const currentTimeMs = usePlayerStore.getState().currentTimeMs;
      const byTime = findCueIndexByTimeMs(filteredCues, currentTimeMs);
      if (byTime !== -1) index = byTime;
    }
    if (index !== undefined && parentRef.current) {
      rowVirtualizer.scrollToIndex(index, { align: 'auto' });
    }
  }, [activeCueId, activeTranslatingCueIds.length, autoFollowPlayhead, userIsScrolling, filteredIndexById, filteredCues, rowVirtualizer]);

  useEffect(() => {
    if (!autoFollowLive || activeTranslatingCueIds.length === 0) return;
    const firstTranslatingId = activeTranslatingCueIds[0];
    const index = filteredIndexById.get(firstTranslatingId);
    if (index !== undefined && parentRef.current) {
      rowVirtualizer.scrollToIndex(index, { align: 'center' });
    }
  }, [activeTranslatingCueIds, autoFollowLive, filteredIndexById, rowVirtualizer]);

  const handleRowClick = useCallback((cue: SubtitleCue, e: React.MouseEvent) => {
    setUserIsScrolling(false);
    if (scrollTimeoutRef.current) clearTimeout(scrollTimeoutRef.current);
    if (e.shiftKey || e.ctrlKey || e.metaKey) {
      toggleSelectCue(cue.id, true);
    } else {
      toggleSelectCue(cue.id, false);
      seekTo(cue.start_ms);
    }
  }, [toggleSelectCue, seekTo]);

  const handleToggleSelect = useCallback((id: number) => {
    toggleSelectCue(id, true);
  }, [toggleSelectCue]);

  const handleJumpNext = useCallback((nextIndex: number, openEditor = false) => {
    const list = filteredCuesRef.current;
    if (nextIndex >= 0 && nextIndex < list.length) {
      const next = list[nextIndex];
      setActiveCueId(next.id);
      seekTo(next.start_ms);
      virtualizerRef.current.scrollToIndex(nextIndex, { align: 'auto' });
      if (openEditor) {
        setAutoEditCueId(next.id);
      }
    }
  }, [setActiveCueId, seekTo]);

  const handleOpenAlternatives = useCallback((cue: SubtitleCue, rect: DOMRect) => {
    if (cue.review_status === 'locked') return;
    setAltPopover({ cueId: cue.id, anchorRect: rect });
  }, []);

  const popoverCue = useMemo(
    () => (altPopover ? cueById.get(altPopover.cueId) || null : null),
    [altPopover, cueById]
  );

  const handleGridKeyDown = useCallback((e: React.KeyboardEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement | null;
    if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.tagName === 'SELECT')) {
      return;
    }
    if (filteredCues.length === 0) return;
    const curIdx = activeCueId !== null ? (filteredIndexById.get(activeCueId) ?? -1) : -1;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      const nextIdx = curIdx < 0 ? 0 : Math.min(filteredCues.length - 1, curIdx + 1);
      handleJumpNext(nextIdx, false);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      const prevIdx = curIdx <= 0 ? 0 : curIdx - 1;
      handleJumpNext(prevIdx, false);
    } else if (e.key === 'Enter' && curIdx >= 0) {
      e.preventDefault();
      setAutoEditCueId(filteredCues[curIdx].id);
    }
  }, [activeCueId, filteredCues, filteredIndexById, handleJumpNext]);

  const translatingSet = useMemo(() => new Set(activeTranslatingCueIds), [activeTranslatingCueIds]);
  const selectedSet = useMemo(() => new Set(selectedCueIds), [selectedCueIds]);

  return (
    <div className="flex flex-col h-full bg-studio-surface border border-studio-border-subtle rounded-panel overflow-hidden">
      {/* Filter & Search Toolbar */}
      <SubtitleGridToolbar
        filterMode={filterMode}
        setFilterMode={setFilterMode}
        totalCount={cues.length}
        filteredCount={filteredCues.length}
        untranslatedCount={counts.untranslated}
        qaIssuesCount={counts.qaIssues}
        signsCount={counts.signs}
        flaggedCount={counts.flagged}
        lockedCount={counts.locked}
        autoFollowPlayhead={autoFollowPlayhead}
        onToggleAutoFollowPlayhead={handleToggleAutoFollowPlayhead}
      />

      {/* Compact Mobile Header Bar (< md) */}
      <div className="flex md:hidden items-center justify-between gap-2 px-3 py-2 bg-studio-elevated border-b border-studio-border-subtle text-xs font-medium text-studio-secondary select-none">
        <label className="flex items-center gap-2 cursor-pointer min-h-[24px]">
          <input
            type="checkbox"
            aria-label={t('gridSelectAllAria')}
            checked={selectedCueIds.length === cues.length && cues.length > 0}
            onChange={(e) => (e.target.checked ? selectAllCues() : clearSelection())}
            className="rounded-badge border-studio-border bg-studio-hover accent-accent-primary cursor-pointer"
          />
          <span>{t('filterAll')}</span>
        </label>
        <div className="flex items-center gap-2">
          {activeTranslatingCueIds.length > 0 && (
            <button
              type="button"
              onClick={() => setAutoFollowLive(!autoFollowLive)}
              className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-badge text-[10px] font-mono transition-colors ${
                autoFollowLive
                  ? 'bg-accent-soft text-accent-primary border border-accent-primary/40'
                  : 'bg-studio-hover text-studio-secondary border border-studio-border-subtle'
              }`}
            >
              <Sparkles className="w-2.5 h-2.5" />
              <span>{autoFollowLive ? t('liveFollowOn') : t('liveFollowOff')}</span>
            </button>
          )}
          <span dir="ltr" className="font-mono tabular-nums ltr-isolated text-[11px] text-studio-secondary">
            {filteredCues.length} / {cues.length}
          </span>
        </div>
      </div>

      {/* Desktop Column Headers (>= md) */}
      <div className="hidden md:grid grid-cols-[44px_52px_115px_115px_64px_1fr_1fr_68px_142px] items-center px-3 py-2 bg-studio-elevated border-b border-studio-border-subtle text-[11px] font-semibold text-studio-secondary select-none">
        <div className="flex items-center justify-center">
          <input
            type="checkbox"
            aria-label={t('gridSelectAllAria')}
            checked={selectedCueIds.length === cues.length && cues.length > 0}
            onChange={(e) => (e.target.checked ? selectAllCues() : clearSelection())}
            className="rounded-badge border-studio-border bg-studio-hover accent-accent-primary cursor-pointer"
          />
        </div>
        <div dir="ltr" className="text-center font-mono tabular-nums ltr-isolated">#</div>
        <div>{t('colStart')}</div>
        <div>{t('colEnd')}</div>
        <div className="text-center">{t('colDur')}</div>
        <div className="flex items-center gap-2 pe-3 text-start min-w-0">
          <span className="truncate">{t('colSourceWithLang', { lang: sourceHeaderLabel })}</span>
          {activeTranslatingCueIds.length > 0 && (
            <button
              type="button"
              onClick={() => setAutoFollowLive(!autoFollowLive)}
              className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-badge text-[10px] font-mono transition-colors ${
                autoFollowLive
                  ? 'bg-accent-soft text-accent-primary border border-accent-primary/40'
                  : 'bg-studio-hover text-studio-secondary border border-studio-border-subtle'
              }`}
            >
              <Sparkles className="w-2.5 h-2.5" />
              <span>{autoFollowLive ? t('liveFollowOn') : t('liveFollowOff')}</span>
            </button>
          )}
        </div>
        <div className="text-start md:border-s md:border-studio-border-subtle md:ps-3 truncate">
          {t('colTargetWithLang', { lang: targetHeaderLabel })}
        </div>
        <div className="text-center">{t('colCps')}</div>
        <div className="text-center">{t('colStatus')}</div>
      </div>

      {/* Virtualized Rows Container */}
      <div
        ref={parentRef}
        tabIndex={0}
        onKeyDown={handleGridKeyDown}
        onWheel={handleUserScroll}
        onTouchMove={handleUserScroll}
        className="flex-1 overflow-x-hidden overflow-y-auto will-change-transform outline-none"
      >
        {cues.length === 0 ? (
          <div className="flex flex-col items-center justify-center h-full text-studio-secondary text-sm gap-3 p-6 text-center">
            <div className="w-12 h-12 rounded-panel bg-studio-elevated border border-studio-border flex items-center justify-center text-accent-primary">
              <Clock className="w-6 h-6" />
            </div>
            <p className="font-semibold text-studio-primary">{t('emptyGridTitle')}</p>
            <p className="text-xs text-studio-secondary max-w-md">{t('emptyGridDesc')}</p>
            <div className="flex flex-wrap items-center justify-center gap-2.5 mt-1">
              {onOpenProjectsHub && (
                <button
                  type="button"
                  onClick={onOpenProjectsHub}
                  className="px-4 py-2 rounded-control bg-accent-primary hover:bg-accent-hover text-accent-ink font-bold text-xs flex items-center gap-1.5 transition-colors"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                  <span>{t('openProjectsHub')}</span>
                </button>
              )}
              <button
                type="button"
                onClick={() => addCue()}
                className="px-3.5 py-2 rounded-control bg-studio-elevated hover:bg-studio-hover border border-studio-border text-studio-primary font-medium text-xs flex items-center gap-1.5 transition-colors"
              >
                <Plus className="w-3.5 h-3.5 text-accent-primary" />
                <span>{t('addCue')}</span>
              </button>
            </div>
          </div>
        ) : filteredCues.length === 0 ? (
          <div className="flex flex-col items-center justify-center h-full text-studio-secondary text-xs gap-2.5 p-6 text-center">
            <p>{t('gridNoMatchingCues')}</p>
            <button
              type="button"
              onClick={() => {
                setFilterMode('all');
                useProjectStore.getState().setSearchTerm('');
              }}
              className="px-3 py-1.5 rounded-control bg-studio-elevated border border-studio-border text-accent-primary hover:bg-studio-hover transition-colors"
            >
              {t('gridResetFilters')}
            </button>
          </div>
        ) : (
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'relative',
            }}
          >
            {rowVirtualizer.getVirtualItems().map((virtualRow) => {
              const cue = filteredCues[virtualRow.index];
              return (
                <SubtitleGridRow
                  key={cue.id}
                  cue={cue}
                  rowIndex={virtualRow.index}
                  virtualStart={virtualRow.start}
                  measureElement={measureRowElement}
                  shouldStartEditing={cue.id === autoEditCueId}
                  onConsumeAutoEdit={handleConsumeAutoEdit}
                  isActive={cue.id === activeCueId}
                  isSelected={selectedSet.has(cue.id)}
                  isTranslating={translatingSet.has(cue.id)}
                  warnings={warningsByCueId.get(cue.id) || EMPTY_WARNINGS}
                  arabicFont={arabicFont}
                  sourceDir={sourceDir}
                  targetDir={targetDir}
                  sourceUsesArabicFont={sourceUsesArabicFont}
                  targetUsesArabicFont={targetUsesArabicFont}
                  totalCues={filteredCues.length}
                  workCharacters={workCharacters}
                  onRowClick={handleRowClick}
                  onToggleSelect={handleToggleSelect}
                  onUpdateCue={updateCue}
                  onJumpNext={handleJumpNext}
                  onOpenAlternatives={handleOpenAlternatives}
                />
              );
            })}
          </div>
        )}
      </div>

      {altPopover && popoverCue && currentProject && (
        <CueAlternativesPopover
          projectId={currentProject.id}
          cue={popoverCue}
          anchorRect={altPopover.anchorRect}
          arabicFont={arabicFont}
          aiConfig={config}
          onApply={(translation) => {
            if (popoverCue.review_status === 'locked') return;
            updateCue(popoverCue.id, { translated_text: translation });
            useToastStore.getState().addToast('success', t('gridAltApplied'));
            setAltPopover(null);
          }}
          onClose={() => setAltPopover(null)}
        />
      )}
    </div>
  );
};
