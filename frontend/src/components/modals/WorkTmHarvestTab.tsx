import React, { useEffect, useRef, useState } from 'react';
import {
  Search,
  Copy,
  Check,
  Loader2,
  Sparkles,
  Lock,
  CheckCircle2,
  Circle,
  X,
  Plus,
  AlertCircle,
} from 'lucide-react';
import { api, HarvestedTermCandidate, WorkTmHit } from '../../services/api';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  workId: string;
  onWorkUpdated: () => Promise<void>;
}

interface EditableCandidate extends HarvestedTermCandidate {
  key: string;
  selected: boolean;
}

export const WorkTmHarvestTab: React.FC<Props> = ({ workId, onWorkUpdated }) => {
  const addToast = useToastStore((s) => s.addToast);
  const t = useI18nStore((s) => s.t);
  const tmReqRef = useRef(0);
  const harvestReqRef = useRef(0);
  const [subTab, setSubTab] = useState<'tm' | 'harvest'>('tm');

  // TM Search state
  const [query, setQuery] = useState('');
  const [approvedOnly, setApprovedOnly] = useState(true);
  const [hits, setHits] = useState<WorkTmHit[]>([]);
  const [tmLoading, setTmLoading] = useState(false);
  const [tmError, setTmError] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  // Glossary Harvest state
  const [harvestApprovedOnly, setHarvestApprovedOnly] = useState(false);
  const [candidates, setCandidates] = useState<EditableCandidate[]>([]);
  const [harvestMeta, setHarvestMeta] = useState<{ episodes: number; cues: number } | null>(null);
  const [harvestLoading, setHarvestLoading] = useState(false);
  const [promoting, setPromoting] = useState(false);
  const [harvestError, setHarvestError] = useState<string | null>(null);

  const runTmSearch = async () => {
    const reqId = ++tmReqRef.current;
    setTmLoading(true);
    setTmError(null);
    try {
      const res = await api.searchWorkTm(workId, query, approvedOnly, 50);
      if (reqId !== tmReqRef.current) return;
      setHits(res.hits || []);
    } catch (e: any) {
      if (reqId !== tmReqRef.current) return;
      setTmError(e?.message || t('tmSearchFailed'));
    } finally {
      if (reqId === tmReqRef.current) setTmLoading(false);
    }
  };

  useEffect(() => {
    if (subTab !== 'tm') return;
    const timer = setTimeout(() => {
      runTmSearch();
    }, 200);
    return () => {
      clearTimeout(timer);
      tmReqRef.current += 1;
    };
  }, [workId, query, approvedOnly, subTab]);

  useEffect(() => {
    harvestReqRef.current += 1;
    setCandidates([]);
    setHarvestMeta(null);
    setHarvestError(null);
    setHarvestLoading(false);
  }, [workId]);

  const handleCopy = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      addToast('success', t('tmCopiedToast'));
      setTimeout(() => setCopiedKey((prev) => (prev === key ? null : prev)), 1500);
    } catch {
      addToast('error', t('tmCopyFailed'));
    }
  };

  const runHarvest = async () => {
    const reqId = ++harvestReqRef.current;
    setHarvestLoading(true);
    setHarvestError(null);
    try {
      const res = await api.harvestWorkGlossary(workId, harvestApprovedOnly, 2);
      if (reqId !== harvestReqRef.current) return;
      setHarvestMeta({ episodes: res.episodes_scanned, cues: res.cues_scanned });
      setCandidates(
        (res.candidates || []).map((c, idx) => ({
          ...c,
          key: `${c.term.toLowerCase()}-${idx}`,
          selected: true,
        }))
      );
    } catch (e: any) {
      if (reqId !== harvestReqRef.current) return;
      setHarvestError(e?.message || t('tmHarvestScanFailed'));
    } finally {
      if (reqId === harvestReqRef.current) setHarvestLoading(false);
    }
  };

  const handlePromoteSelected = async () => {
    const picked = candidates.filter((c) => c.selected && c.term.trim() && c.target.trim());
    if (picked.length === 0) return;
    setPromoting(true);
    setHarvestError(null);
    try {
      const res = await api.promoteHarvestedTerms(
        workId,
        picked.map((c) => ({
          term: c.term.trim(),
          target: c.target.trim(),
          category: c.category || 'term',
          is_locked: true,
        }))
      );
      await onWorkUpdated();
      const promotedKeys = new Set(picked.map((p) => p.key));
      setCandidates((prev) => prev.filter((c) => !promotedKeys.has(c.key)));
      const msg = [t('tmHarvestAddedCount', { count: res.added })];
      if (res.skipped_duplicates > 0) msg.push(t('tmHarvestSkippedDup', { count: res.skipped_duplicates }));
      addToast(res.added > 0 ? 'success' : 'info', msg.join(' • '));
    } catch (e: any) {
      setHarvestError(e?.message || t('tmPromoteFailed'));
    } finally {
      setPromoting(false);
    }
  };

  const selectedCount = candidates.filter((c) => c.selected).length;

  return (
    <div className="flex flex-col gap-3 h-full min-h-0">
      {/* Sub-tabs */}
      <div className="flex items-center gap-2 border-b border-obsidian-border pb-2 shrink-0">
        <button
          type="button"
          onClick={() => setSubTab('tm')}
          className={`px-3 py-1.5 rounded-md text-xs font-semibold flex items-center gap-1.5 border transition-colors ${
            subTab === 'tm'
              ? 'bg-brand-primary/15 border-brand-primary text-brand-primary'
              : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:text-studio-primary'
          }`}
        >
          <Search className="w-3.5 h-3.5" />
          <span>{t('tmTabSearch')}</span>
        </button>
        <button
          type="button"
          onClick={() => setSubTab('harvest')}
          className={`px-3 py-1.5 rounded-md text-xs font-semibold flex items-center gap-1.5 border transition-colors ${
            subTab === 'harvest'
              ? 'bg-indigo-600/20 border-indigo-500 text-indigo-300'
              : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:text-studio-primary'
          }`}
        >
          <Sparkles className="w-3.5 h-3.5" />
          <span>{t('tmTabHarvest')}</span>
        </button>
      </div>

      {subTab === 'tm' ? (
        <div className="flex flex-col gap-2.5 flex-1 min-h-0">
          <div className="flex flex-wrap items-center gap-2.5 shrink-0">
            <div className="flex-1 min-w-[200px] flex items-center gap-2 bg-obsidian-canvas border border-obsidian-border focus-within:border-brand-primary rounded-md px-2.5 py-1.5">
              <Search className="w-3.5 h-3.5 text-studio-secondary shrink-0" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t('tmSearchPlaceholder')}
                className="flex-1 bg-transparent text-xs outline-none text-studio-primary"
              />
            </div>
            <label className="inline-flex items-center gap-1.5 text-[11px] text-studio-secondary cursor-pointer">
              <input
                type="checkbox"
                checked={approvedOnly}
                onChange={(e) => setApprovedOnly(e.target.checked)}
                className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
              />
              <span>{t('tmApprovedLockedOnly')}</span>
            </label>
            <span className="text-[10px] font-mono text-studio-muted ltr-isolated">{hits.length}</span>
          </div>

          {tmError && (
            <div className="p-2 rounded bg-rose-950/60 border border-rose-800/50 text-status-danger text-[11px] flex items-center gap-2">
              <AlertCircle className="w-3.5 h-3.5 shrink-0" />
              <span>{tmError}</span>
            </div>
          )}

          <div className="flex-1 overflow-y-auto flex flex-col gap-1.5 pe-1">
            {tmLoading ? (
              <div className="flex items-center justify-center py-12 text-studio-secondary gap-2">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>{t('tmSearchingEpisodes')}</span>
              </div>
            ) : hits.length === 0 ? (
              <div className="py-12 text-center text-studio-muted text-xs">
                {t('tmNoMatches')}
              </div>
            ) : (
              hits.map((hit) => {
                const rowKey = `${hit.project_id}:${hit.cue_id}`;
                const statusBadge =
                  hit.review_status === 'locked'
                    ? { Icon: Lock, label: t('tmStatusLocked'), cls: 'bg-indigo-950/80 text-indigo-300 border-indigo-700/50' }
                    : hit.review_status === 'reviewed'
                    ? { Icon: CheckCircle2, label: t('tmStatusReviewed'), cls: 'bg-emerald-950/80 text-emerald-300 border-emerald-700/50' }
                    : { Icon: Circle, label: t('tmStatusDraft'), cls: 'bg-studio-elevated text-studio-secondary border-studio-border-strong/50' };
                const StatusIcon = statusBadge.Icon;
                return (
                  <div
                    key={rowKey}
                    className="p-2.5 rounded-lg bg-obsidian-canvas border border-obsidian-border flex flex-col gap-1.5"
                  >
                    <div className="flex items-center justify-between gap-2 text-[10px]">
                      <div className="flex items-center gap-1.5 min-w-0">
                        <span className="px-1.5 py-0.5 rounded bg-obsidian-hover text-studio-secondary truncate max-w-[180px]">
                          {hit.project_name}
                        </span>
                        <span className="font-mono text-indigo-400 ltr-isolated">#{hit.cue_id}</span>
                        <span className={`inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border ${statusBadge.cls}`}>
                          <StatusIcon className="w-2.5 h-2.5" />
                          {statusBadge.label}
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => handleCopy(rowKey, hit.translated_text)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-obsidian-hover hover:bg-brand-primary/20 border border-obsidian-border text-studio-primary text-[10px] shrink-0"
                      >
                        {copiedKey === rowKey ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                        <span>{copiedKey === rowKey ? t('tmCopiedBtn') : t('tmCopyBtn')}</span>
                      </button>
                    </div>
                    <p className="text-[11px] text-studio-secondary ltr-isolated">{hit.source_text}</p>
                    <p className="text-sm text-status-success leading-relaxed select-text">{hit.translated_text}</p>
                  </div>
                );
              })
            )}
          </div>
        </div>
      ) : (
        <div className="flex flex-col gap-2.5 flex-1 min-h-0">
          <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
            <div className="flex items-center gap-3">
              <button
                type="button"
                disabled={harvestLoading}
                onClick={runHarvest}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-semibold text-xs"
              >
                {harvestLoading ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Sparkles className="w-3.5 h-3.5" />}
                <span>{t('tmScanExtractBtn')}</span>
              </button>
              <label className="inline-flex items-center gap-1.5 text-[11px] text-studio-secondary cursor-pointer">
                <input
                  type="checkbox"
                  checked={harvestApprovedOnly}
                  onChange={(e) => setHarvestApprovedOnly(e.target.checked)}
                  className="rounded border-obsidian-border bg-obsidian-canvas accent-brand-primary"
                />
                <span>{t('tmApprovedOnly')}</span>
              </label>
            </div>
            {selectedCount > 0 && (
              <button
                type="button"
                disabled={promoting}
                onClick={handlePromoteSelected}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-md bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold text-xs"
              >
                {promoting ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Plus className="w-3.5 h-3.5" />}
                <span>{t('tmPromoteSelectedBtn', { count: selectedCount })}</span>
              </button>
            )}
          </div>

          {harvestMeta && (
            <p className="text-[10px] text-studio-secondary shrink-0">
              {t('tmHarvestMeta', { episodes: harvestMeta.episodes, cues: harvestMeta.cues })}
            </p>
          )}

          {harvestError && (
            <div className="p-2 rounded bg-rose-950/60 border border-rose-800/50 text-status-danger text-[11px] flex items-center gap-2">
              <AlertCircle className="w-3.5 h-3.5 shrink-0" />
              <span>{harvestError}</span>
            </div>
          )}

          <div className="flex-1 overflow-y-auto flex flex-col gap-1.5 pe-1">
            {harvestLoading ? (
              <div className="flex items-center justify-center py-12 text-studio-secondary gap-2">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>{t('tmAnalyzingTerms')}</span>
              </div>
            ) : candidates.length === 0 ? (
              <div className="py-12 text-center text-studio-muted text-xs">
                {harvestMeta ? t('tmNoNewCandidates') : t('tmScanPrompt')}
              </div>
            ) : (
              candidates.map((cand) => (
                <div
                  key={cand.key}
                  className="p-2 rounded-lg bg-obsidian-canvas border border-obsidian-border flex flex-wrap items-center gap-2 text-xs"
                >
                  <input
                    type="checkbox"
                    checked={cand.selected}
                    onChange={(e) =>
                      setCandidates((prev) =>
                        prev.map((c) => (c.key === cand.key ? { ...c, selected: e.target.checked } : c))
                      )
                    }
                    className="rounded border-obsidian-border bg-obsidian-card accent-brand-primary cursor-pointer"
                  />
                  <input
                    type="text"
                    value={cand.term}
                    onChange={(e) =>
                      setCandidates((prev) =>
                        prev.map((c) => (c.key === cand.key ? { ...c, term: e.target.value } : c))
                      )
                    }
                    className="w-36 bg-obsidian-card border border-obsidian-border rounded px-2 py-1 text-[11px] ltr-isolated outline-none focus:border-brand-primary"
                  />
                  <input
                    type="text"
                    value={cand.target}
                    onChange={(e) =>
                      setCandidates((prev) =>
                        prev.map((c) => (c.key === cand.key ? { ...c, target: e.target.value } : c))
                      )
                    }
                    className="flex-1 min-w-[140px] bg-obsidian-card border border-obsidian-border rounded px-2 py-1 text-[11px] text-status-success outline-none focus:border-brand-primary"
                  />
                  <select
                    value={cand.category}
                    onChange={(e) =>
                      setCandidates((prev) =>
                        prev.map((c) => (c.key === cand.key ? { ...c, category: e.target.value } : c))
                      )
                    }
                    className="bg-obsidian-card border border-obsidian-border rounded px-1.5 py-1 text-[10px] outline-none"
                  >
                    <option value="term">{t('tmCatTerm')}</option>
                    <option value="location">{t('tmCatLocation')}</option>
                    <option value="organization">{t('tmCatOrg')}</option>
                    <option value="title">{t('tmCatTitle')}</option>
                    <option value="ability">{t('tmCatAbility')}</option>
                  </select>
                  <span className="px-1.5 py-0.5 rounded bg-indigo-950/80 border border-indigo-700/50 text-indigo-300 font-mono text-[10px] ltr-isolated">
                    ×{cand.occurrences}
                  </span>
                  <button
                    type="button"
                    onClick={() => setCandidates((prev) => prev.filter((c) => c.key !== cand.key))}
                    title={t('tmDismissCandidateTitle')}
                    className="p-1 rounded text-studio-muted hover:text-rose-400"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </div>
  );
};
