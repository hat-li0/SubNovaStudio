import React, { useMemo, useState } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { useWorksStore } from '../../store/worksStore';
import { useI18nStore } from '../../store/i18nStore';
import { GlossaryEntry } from '../../core/types';
import { Plus, Trash2, BookOpen, Save, Sparkles, Loader2, Edit3, Search, BookMarked } from 'lucide-react';
import { runBackgroundMediaRecognition } from '../../services/mediaTasks';

export const GlossaryManager: React.FC = () => {
  const currentProject = useProjectStore((s) => s.currentProject);
  const updateGlossary = useProjectStore((s) => s.updateGlossary);
  const saveCurrentProject = useProjectStore((s) => s.saveCurrentProject);
  const linkedWork = useWorksStore((s) => s.linkedWork);
  const openStudio = useWorksStore((s) => s.openStudio);
  const openResearch = useWorksStore((s) => s.openResearch);
  const t = useI18nStore((s) => s.t);
  const isAr = useI18nStore((s) => s.locale) === 'ar';

  const glossary = currentProject?.glossary || [];

  const [term, setTerm] = useState('');
  const [target, setTarget] = useState('');
  const [notes, setNotes] = useState('');
  const [gender, setGender] = useState<string>('term');
  const [keepOriginal, setKeepOriginal] = useState(false);
  const [editingOriginalTerm, setEditingOriginalTerm] = useState<string | null>(null);
  const [searchQ, setSearchQ] = useState('');
  const [isRecognizing, setIsRecognizing] = useState(false);
  const [recognizeStatus, setRecognizeStatus] = useState<string | null>(null);

  const filteredGlossary = useMemo(() => {
    const q = searchQ.trim().toLowerCase();
    if (!q) return glossary;
    return glossary.filter(
      (g) =>
        g.term.toLowerCase().includes(q) ||
        g.target.toLowerCase().includes(q) ||
        (g.notes || '').toLowerCase().includes(q)
    );
  }, [glossary, searchQ]);

  const handleAutoRecognize = async () => {
    if (!currentProject) return;
    const targetProjectId = currentProject.id;
    setIsRecognizing(true);
    setRecognizeStatus(null);
    try {
      await useProjectStore.getState().flushPendingSave();
      const res = await runBackgroundMediaRecognition(
        targetProjectId,
        currentProject.original_filename || currentProject.name,
        'modal'
      );
      setRecognizeStatus(
        t('glossaryRecognizedMsg', {
          title: res.work_title || res.cleaned_filename_title,
          count: res.saved_count,
        })
      );
    } catch (err: any) {
      setRecognizeStatus(t('glossaryRecognizeFailed', { error: err.message }));
    } finally {
      setIsRecognizing(false);
    }
  };

  const resetForm = () => {
    setTerm('');
    setTarget('');
    setNotes('');
    setGender('term');
    setKeepOriginal(false);
    setEditingOriginalTerm(null);
  };

  const handleAddOrSave = () => {
    if (!term.trim() || !target.trim()) return;
    const isChar = gender === 'male' || gender === 'female';
    const newEntry: GlossaryEntry = {
      term: term.trim(),
      target: target.trim(),
      notes: notes.trim() || undefined,
      gender: gender !== 'term' ? gender : undefined,
      category: isChar ? 'character' : gender === 'forbidden' ? 'forbidden' : 'term',
      keep_original: keepOriginal || undefined,
    };
    const removeKey = (editingOriginalTerm || term.trim()).toLowerCase();
    const updated = [
      ...glossary.filter((g) => g.term.toLowerCase() !== removeKey && g.term.toLowerCase() !== term.trim().toLowerCase()),
      newEntry,
    ];
    updateGlossary(updated);
    saveCurrentProject();
    resetForm();
  };

  const handleEdit = (entry: GlossaryEntry) => {
    setEditingOriginalTerm(entry.term);
    setTerm(entry.term);
    setTarget(entry.target);
    setNotes(entry.notes || '');
    setGender(entry.gender || 'term');
    setKeepOriginal(Boolean(entry.keep_original));
  };

  const handleRemove = (termToRemove: string) => {
    const updated = glossary.filter((g) => g.term !== termToRemove);
    updateGlossary(updated);
    saveCurrentProject();
  };

  return (
    <div className="flex flex-col h-full bg-obsidian-card p-4 text-xs text-studio-secondary gap-3.5 overflow-y-auto select-none">
      <div className="flex items-center justify-between border-b border-obsidian-border pb-2">
        <div className="flex items-center gap-1.5 font-semibold text-studio-primary">
          <BookOpen className="w-4 h-4 text-brand-primary" />
          <span>{t('glossaryLocalTitle')}</span>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={handleAutoRecognize}
            disabled={isRecognizing || !currentProject}
            className="flex items-center gap-1 px-2 py-1 rounded bg-indigo-600/30 hover:bg-indigo-600/50 text-indigo-300 border border-indigo-500/40 text-[10px] transition-colors disabled:opacity-50"
            title={t('glossaryAutoRecognizeTitle')}
          >
            {isRecognizing ? <Loader2 className="w-3 h-3 animate-spin" /> : <Sparkles className="w-3 h-3 text-indigo-400" />}
            <span>{t('glossaryAutoRecognizeBtn')}</span>
          </button>
          <span className="text-[10px] text-studio-muted font-mono ltr-isolated">{glossary.length}</span>
        </div>
      </div>

      {/* Linked Permanent Work Banner */}
      <div className="bg-obsidian-canvas border border-brand-primary/30 rounded-lg p-2.5 flex items-center justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-1.5 text-[11px] font-semibold text-studio-primary">
            <BookMarked className="w-3.5 h-3.5 text-brand-primary shrink-0" />
            <span className="truncate">
              {linkedWork
                ? t('glossaryLinkedArchiveLabel', {
                    title: linkedWork.arabic_title || linkedWork.canonical_title,
                  })
                : t('glossaryNotLinkedArchive')}
            </span>
          </div>
          {linkedWork && (
            <p className="text-[10px] text-studio-secondary mt-0.5">
              {t('glossaryLinkedAutoApply', {
                chars: linkedWork.characters.length,
                terms: linkedWork.terms.length,
              })}
            </p>
          )}
        </div>
        <button
          type="button"
          onClick={() => (linkedWork ? openStudio(linkedWork.id) : openResearch(null))}
          className="px-2.5 py-1 rounded bg-brand-primary/15 hover:bg-brand-primary/25 border border-brand-primary/40 text-brand-primary text-[10px] font-bold shrink-0"
        >
          {linkedWork ? t('glossaryOpenArchive') : t('glossaryLinkSearch')}
        </button>
      </div>

      {recognizeStatus && (
        <div className="bg-indigo-950/40 border border-indigo-700/50 rounded p-2 text-[11px] text-accent-indigo flex items-center justify-between">
          <span>{recognizeStatus}</span>
          <button type="button" onClick={() => setRecognizeStatus(null)} className="text-studio-secondary hover:text-studio-primary ms-2">×</button>
        </div>
      )}

      {/* Add / Edit Form */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2">
        <span className="font-semibold text-studio-secondary text-[11px]">
          {editingOriginalTerm ? t('glossaryEditRule', { term: editingOriginalTerm }) : t('glossaryAddRule')}
        </span>
        <div className="grid grid-cols-2 gap-2">
          <div>
            <label className="text-[10px] text-studio-muted mb-0.5 block">{t('glossarySourceTermLabel')}</label>
            <input
              type="text"
              value={term}
              onChange={(e) => setTerm(e.target.value)}
              placeholder="Captain, John"
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-studio-primary outline-none text-xs ltr-isolated"
            />
          </div>
          <div>
            <label className="text-[10px] text-studio-muted mb-0.5 block">{t('glossaryTargetTermLabel')}</label>
            <input
              type="text"
              dir="rtl"
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              placeholder={t('glossaryTargetPlaceholder')}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-studio-primary outline-none text-xs font-arabic"
            />
          </div>
        </div>
        <div className="grid grid-cols-2 gap-2">
          <div>
            <label className="text-[10px] text-studio-muted mb-0.5 block">{t('glossaryCategoryLabel')}</label>
            <select
              value={gender}
              onChange={(e) => setGender(e.target.value)}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-studio-primary outline-none text-xs"
            >
              <option value="term">{t('glossaryCatTerm')}</option>
              <option value="female">{t('glossaryCatFemale')}</option>
              <option value="male">{t('glossaryCatMale')}</option>
              <option value="forbidden">{t('glossaryCatForbidden')}</option>
            </select>
          </div>
          <div>
            <label className="text-[10px] text-studio-muted mb-0.5 block">{t('glossaryNotesLabel')}</label>
            <input
              type="text"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              placeholder={t('glossaryNotesPlaceholder')}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-studio-primary outline-none text-xs"
            />
          </div>
        </div>
        <label className="flex items-center gap-2 text-[11px] text-studio-secondary cursor-pointer select-none mt-0.5">
          <input
            type="checkbox"
            checked={keepOriginal}
            onChange={(e) => setKeepOriginal(e.target.checked)}
            className="rounded border-obsidian-border bg-obsidian-hover accent-brand-primary"
          />
          <span>{isAr ? 'إبقاء المصطلح الأصلي دون ترجمة' : 'Keep original term untranslated'}</span>
        </label>
        <div className="flex items-center justify-end gap-2 mt-1">
          {editingOriginalTerm && (
            <button
              type="button"
              onClick={resetForm}
              className="px-2.5 py-1 rounded bg-obsidian-hover text-studio-secondary text-xs"
            >
              {t('glossaryCancel')}
            </button>
          )}
          <button
            type="button"
            onClick={handleAddOrSave}
            disabled={!term.trim() || !target.trim()}
            className="px-3 py-1.5 rounded bg-brand-primary hover:bg-brand-hover disabled:opacity-40 text-slate-950 font-bold flex items-center gap-1.5 transition-colors text-xs"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>{editingOriginalTerm ? t('glossarySaveEdit') : t('glossaryAddBtn')}</span>
          </button>
        </div>
      </div>

      {/* Search Local Glossary */}
      {glossary.length > 0 && (
        <div className="flex items-center gap-1.5 bg-obsidian-canvas border border-obsidian-border rounded px-2.5 py-1">
          <Search className="w-3.5 h-3.5 text-studio-muted" />
          <input
            type="search"
            value={searchQ}
            onChange={(e) => setSearchQ(e.target.value)}
            placeholder={t('glossaryFilterPlaceholder')}
            className="w-full bg-transparent text-xs text-studio-primary outline-none"
          />
        </div>
      )}

      {/* Existing Glossary List */}
      <div className="flex-1 flex flex-col gap-1.5 overflow-y-auto">
        {filteredGlossary.length === 0 ? (
          <div className="text-center py-6 text-slate-600">{t('glossaryEmpty')}</div>
        ) : (
          filteredGlossary.map((entry) => (
            <div
              key={entry.term}
              className="flex items-center justify-between p-2 rounded bg-obsidian-canvas border border-obsidian-border hover:border-studio-border transition-colors"
            >
              <div className="flex flex-col gap-0.5 min-w-0">
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="font-semibold text-studio-primary ltr-isolated">{entry.term}</span>
                  <span className="text-slate-600">➔</span>
                  <span className="font-arabic font-medium text-emerald-400" dir="rtl">
                    {entry.target}
                  </span>
                  {entry.gender === 'female' && (
                    <span className="px-1.5 py-0.2 text-[9px] rounded-badge bg-accent-indigo-soft text-accent-indigo border border-accent-indigo/35">
                      {t('glossaryBadgeFemale')}
                    </span>
                  )}
                  {entry.gender === 'male' && (
                    <span className="px-1.5 py-0.2 text-[9px] rounded bg-sky-950/70 text-sky-300 border border-sky-700/40">
                      {t('glossaryBadgeMale')}
                    </span>
                  )}
                  {entry.gender === 'forbidden' && (
                    <span className="px-1.5 py-0.2 text-[9px] rounded bg-rose-950/70 text-rose-300 border border-rose-700/40">
                      {t('glossaryBadgeForbidden')}
                    </span>
                  )}
                  {entry.keep_original && (
                    <span className="px-1.5 py-0.2 text-[9px] rounded bg-amber-950/70 text-amber-300 border border-amber-700/40">
                      {isAr ? 'إبقاء الأصل' : 'Keep Original'}
                    </span>
                  )}
                </div>
                {entry.notes && <span className="text-[10px] text-studio-muted italic">{entry.notes}</span>}
              </div>
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  onClick={() => handleEdit(entry)}
                  className="p-1 rounded hover:bg-obsidian-hover text-studio-secondary hover:text-brand-primary transition-colors"
                  title={t('glossaryEditTitle')}
                >
                  <Edit3 className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => handleRemove(entry.term)}
                  className="p-1 rounded hover:bg-rose-950/60 text-studio-muted hover:text-rose-400 transition-colors"
                  title={t('glossaryDeleteTitle')}
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          ))
        )}
      </div>

      <button
        type="button"
        onClick={saveCurrentProject}
        className="w-full py-2 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-primary font-medium flex items-center justify-center gap-1.5 transition-colors mt-auto"
      >
        <Save className="w-3.5 h-3.5" />
        <span>{t('glossarySaveProjectBtn')}</span>
      </button>
    </div>
  );
};
