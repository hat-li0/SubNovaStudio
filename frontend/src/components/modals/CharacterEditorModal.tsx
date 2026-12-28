import React, { useEffect, useState } from 'react';
import { X, Lock, Unlock, Plus, Trash2, Save, UserCheck, AlertTriangle } from 'lucide-react';
import {
  CharacterCatchphrase,
  CharacterGender,
  CharacterRelationship,
  CharacterRole,
  SpeechFormality,
  WorkCharacter,
} from '../../core/types';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  workId: string;
  initialCharacter?: WorkCharacter | null;
  availableCharacterNames: string[];
  onSave: (data: Partial<WorkCharacter>, existingId?: string) => Promise<void>;
}

const SPEECH_PRESET_CHIPS = [
  { labelKey: 'charTplMilitaryLabel', formality: 'military', styleKey: 'charTplMilitaryStyle' },
  { labelKey: 'charTplRoyalLabel', formality: 'royal', styleKey: 'charTplRoyalStyle' },
  { labelKey: 'charTplStoicLabel', formality: 'stoic', styleKey: 'charTplStoicStyle' },
  { labelKey: 'charTplPoliteLabel', formality: 'polite', styleKey: 'charTplPoliteStyle' },
  { labelKey: 'charTplImpulsiveLabel', formality: 'casual', styleKey: 'charTplImpulsiveStyle' },
  { labelKey: 'charTplArchaicLabel', formality: 'archaic', styleKey: 'charTplArchaicStyle' },
  { labelKey: 'charTplChildlikeLabel', formality: 'childlike', styleKey: 'charTplChildlikeStyle' },
] as const;

export const CharacterEditorModal: React.FC<Props> = ({
  isOpen,
  onClose,
  initialCharacter,
  availableCharacterNames,
  onSave,
}) => {
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);
  const [sourceName, setSourceName] = useState('');
  const [arabicName, setArabicName] = useState('');
  const [aliasesText, setAliasesText] = useState('');
  const [gender, setGender] = useState<CharacterGender>('male');
  const [role, setRole] = useState<CharacterRole>('supporting');
  const [isPinned, setIsPinned] = useState(false);
  const [formality, setFormality] = useState<SpeechFormality>('casual');
  const [personality, setPersonality] = useState('');
  const [speechStyle, setSpeechStyle] = useState('');
  const [addressRules, setAddressRules] = useState('');
  const [relationships, setRelationships] = useState<CharacterRelationship[]>([]);
  const [catchphrases, setCatchphrases] = useState<CharacterCatchphrase[]>([]);
  const [notes, setNotes] = useState('');
  const [isLocked, setIsLocked] = useState(true);
  const [isSaving, setIsSaving] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    if (initialCharacter) {
      setSourceName(initialCharacter.source_name || '');
      setArabicName(initialCharacter.arabic_name || '');
      setAliasesText((initialCharacter.aliases || []).join(locale === 'ar' ? '، ' : ', '));
      setGender(initialCharacter.gender || 'unknown');
      setRole(initialCharacter.role || 'supporting');
      setIsPinned(Boolean(initialCharacter.is_pinned));
      setFormality(initialCharacter.formality || 'casual');
      setPersonality(initialCharacter.personality || '');
      setSpeechStyle(initialCharacter.speech_style || '');
      setAddressRules(initialCharacter.address_rules || '');
      setRelationships(initialCharacter.relationships || []);
      setCatchphrases(initialCharacter.catchphrases || []);
      setNotes(initialCharacter.notes || '');
      setIsLocked(true); // Manual edits lock by default to protect against internet overwrite
    } else {
      setSourceName('');
      setArabicName('');
      setAliasesText('');
      setGender('male');
      setRole('supporting');
      setIsPinned(false);
      setFormality('casual');
      setPersonality('');
      setSpeechStyle('');
      setAddressRules('');
      setRelationships([]);
      setCatchphrases([]);
      setNotes('');
      setIsLocked(true);
    }
    setErrorMsg(null);
  }, [isOpen, initialCharacter]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isSaving) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isOpen, isSaving, onClose]);

  if (!isOpen) return null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!sourceName.trim() || !arabicName.trim()) {
      setErrorMsg(t('charErrNamesRequired'));
      return;
    }
    setIsSaving(true);
    setErrorMsg(null);
    try {
      const aliases = aliasesText
        .split(/[,،\n]+/)
        .map((s) => s.trim())
        .filter(Boolean);
      await onSave(
        {
          source_name: sourceName.trim(),
          arabic_name: arabicName.trim(),
          aliases,
          gender,
          role,
          is_pinned: isPinned || role === 'main',
          formality,
          personality: personality.trim(),
          speech_style: speechStyle.trim(),
          address_rules: addressRules.trim(),
          relationships: relationships.filter((r) => r.target_name.trim()),
          catchphrases: catchphrases.filter((c) => c.source.trim() && c.target.trim()),
          notes: notes.trim(),
          is_locked: isLocked,
        },
        initialCharacter?.id
      );
      onClose();
    } catch (err: any) {
      setErrorMsg(err?.message || t('charErrSaveFailed'));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-[60] bg-black/75 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={() => { if (!isSaving) onClose(); }}
    >
      <div
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-2xl max-h-[90vh] shadow-2xl overflow-hidden flex flex-col text-xs text-studio-primary"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2 font-bold text-sm text-studio-primary">
            <UserCheck className="w-4 h-4 text-brand-primary" />
            <span>{initialCharacter ? t('charModalEditTitle') : t('charModalAddTitle')}</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-5 flex flex-col gap-4 overflow-y-auto">
          {errorMsg && (
            <div className="p-2.5 rounded bg-rose-950/60 border border-rose-700/50 text-status-danger text-xs">
              {errorMsg}
            </div>
          )}

          {/* Basic Info */}
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">{t('charSourceNameLabel')}</label>
              <input
                type="text"
                value={sourceName}
                onChange={(e) => setSourceName(e.target.value)}
                placeholder="Levi Ackerman"
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none focus:border-brand-primary ltr-isolated"
              />
            </div>
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">{t('charArabicNameLabel')}</label>
              <input
                type="text"
                dir="rtl"
                value={arabicName}
                onChange={(e) => setArabicName(e.target.value)}
                placeholder={t('charArabicNamePlaceholder')}
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none focus:border-brand-primary font-arabic"
              />
            </div>
          </div>

          <div>
            <label className="text-[11px] text-studio-secondary mb-1 block">
              {t('charAliasesLabel')}
            </label>
            <input
              type="text"
              value={aliasesText}
              onChange={(e) => setAliasesText(e.target.value)}
              placeholder={t('charAliasesPlaceholder')}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none focus:border-brand-primary"
            />
          </div>

          {/* Gender, Role, Formality, Pin */}
          <div className="grid grid-cols-2 md:grid-cols-4 gap-3">
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">{t('charGenderLabel')}</label>
              <select
                value={gender}
                onChange={(e) => setGender(e.target.value as CharacterGender)}
                className={`w-full bg-obsidian-hover border rounded-md px-2 py-1.5 text-xs outline-none ${
                  gender === 'unknown' ? 'border-amber-500 text-amber-300' : 'border-obsidian-border text-studio-primary'
                }`}
              >
                <option value="male">{t('charGenderMale')}</option>
                <option value="female">{t('charGenderFemale')}</option>
                <option value="neutral">{t('charGenderNeutral')}</option>
                <option value="unknown">{t('charGenderUnknown')}</option>
              </select>
            </div>
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">{t('charRoleLabel')}</label>
              <select
                value={role}
                onChange={(e) => setRole(e.target.value as CharacterRole)}
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2 py-1.5 text-xs text-studio-primary outline-none"
              >
                <option value="main">{t('charRoleMain')}</option>
                <option value="supporting">{t('charRoleSupporting')}</option>
                <option value="antagonist">{t('charRoleAntagonist')}</option>
                <option value="minor">{t('charRoleMinor')}</option>
              </select>
            </div>
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">{t('charFormalityLabel')}</label>
              <select
                value={formality}
                onChange={(e) => setFormality(e.target.value as SpeechFormality)}
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2 py-1.5 text-xs text-studio-primary outline-none"
              >
                <option value="casual">{t('charFormCasual')}</option>
                <option value="formal">{t('charFormFormal')}</option>
                <option value="military">{t('charFormMilitary')}</option>
                <option value="royal">{t('charFormRoyal')}</option>
                <option value="stoic">{t('charFormStoic')}</option>
                <option value="polite">{t('charFormPolite')}</option>
                <option value="archaic">{t('charFormArchaic')}</option>
                <option value="slang">{t('charFormSlang')}</option>
                <option value="childlike">{t('charFormChildlike')}</option>
              </select>
            </div>
            <div className="flex flex-col justify-end">
              <label className="flex items-center gap-2 px-2.5 py-1.5 rounded-md bg-obsidian-canvas border border-obsidian-border cursor-pointer">
                <input
                  type="checkbox"
                  checked={isPinned || role === 'main'}
                  onChange={(e) => setIsPinned(e.target.checked)}
                  className="accent-brand-primary"
                />
                <span className="text-[11px] text-studio-primary">{t('charPinEveryBatch')}</span>
              </label>
            </div>
          </div>

          {gender === 'unknown' && (
            <div className="flex items-center gap-2 p-2 rounded bg-amber-950/40 border border-amber-700/50 text-status-warning text-[11px]">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>{t('charUnknownGenderHint')}</span>
            </div>
          )}

          {/* Speech Style Presets & Details */}
          <div className="bg-obsidian-canvas border border-obsidian-border rounded-lg p-3 flex flex-col gap-2.5">
            <span className="text-[11px] font-semibold text-studio-primary">{t('charQuickTemplates')}</span>
            <div className="flex flex-wrap gap-1.5">
              {SPEECH_PRESET_CHIPS.map((chip) => (
                <button
                  key={chip.labelKey}
                  type="button"
                  onClick={() => {
                    setFormality(chip.formality);
                    setSpeechStyle(t(chip.styleKey));
                  }}
                  className="px-2 py-1 rounded-md bg-obsidian-hover hover:bg-brand-primary/20 border border-obsidian-border hover:border-brand-primary/50 text-[10px] text-studio-secondary hover:text-brand-primary transition-colors"
                >
                  {t(chip.labelKey)}
                </button>
              ))}
            </div>
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">{t('charSpeechStyleLabel')}</label>
              <textarea
                rows={2}
                value={speechStyle}
                onChange={(e) => setSpeechStyle(e.target.value)}
                placeholder={t('charSpeechStylePlaceholder')}
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none focus:border-brand-primary"
              />
            </div>
            <div>
              <label className="text-[11px] text-studio-secondary mb-1 block">
                {t('charAddressRulesLabel')}
              </label>
              <textarea
                rows={2}
                value={addressRules}
                onChange={(e) => setAddressRules(e.target.value)}
                placeholder={t('charAddressRulesPlaceholder')}
                className="w-full bg-obsidian-hover border border-obsidian-border rounded-md px-2.5 py-1.5 text-studio-primary outline-none focus:border-brand-primary"
              />
            </div>
          </div>

          {/* Relationships Builder */}
          <div className="bg-obsidian-canvas border border-obsidian-border rounded-lg p-3 flex flex-col gap-2">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold text-studio-primary">{t('charRelationsTitle')}</span>
              <button
                type="button"
                onClick={() => setRelationships([...relationships, { target_name: '', relation: '', address_style: '' }])}
                className="px-2 py-0.5 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-[10px] text-brand-primary flex items-center gap-1"
              >
                <Plus className="w-3 h-3" />
                <span>{t('charAddRelationBtn')}</span>
              </button>
            </div>
            {relationships.map((rel, idx) => (
              <div key={idx} className="grid grid-cols-[1fr_1fr_1fr_28px] gap-1.5 items-center">
                <input
                  type="text"
                  list="work-char-names-datalist"
                  value={rel.target_name}
                  onChange={(e) => {
                    const next = [...relationships];
                    next[idx] = { ...rel, target_name: e.target.value };
                    setRelationships(next);
                  }}
                  placeholder={t('charRelTargetPlaceholder')}
                  className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-primary outline-none"
                />
                <input
                  type="text"
                  value={rel.relation}
                  onChange={(e) => {
                    const next = [...relationships];
                    next[idx] = { ...rel, relation: e.target.value };
                    setRelationships(next);
                  }}
                  placeholder={t('charRelTypePlaceholder')}
                  className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-primary outline-none"
                />
                <input
                  type="text"
                  value={rel.address_style}
                  onChange={(e) => {
                    const next = [...relationships];
                    next[idx] = { ...rel, address_style: e.target.value };
                    setRelationships(next);
                  }}
                  placeholder={t('charRelTonePlaceholder')}
                  className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-primary outline-none"
                />
                <button
                  type="button"
                  onClick={() => setRelationships(relationships.filter((_, i) => i !== idx))}
                  className="p-1 text-studio-muted hover:text-rose-400"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
            <datalist id="work-char-names-datalist">
              {availableCharacterNames.map((n) => (
                <option key={n} value={n} />
              ))}
            </datalist>
          </div>

          {/* Catchphrases */}
          <div className="bg-obsidian-canvas border border-obsidian-border rounded-lg p-3 flex flex-col gap-2">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold text-studio-primary">{t('charCatchphrasesTitle')}</span>
              <button
                type="button"
                onClick={() => setCatchphrases([...catchphrases, { source: '', target: '', notes: '' }])}
                className="px-2 py-0.5 rounded bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-[10px] text-emerald-400 flex items-center gap-1"
              >
                <Plus className="w-3 h-3" />
                <span>{t('charAddCatchphraseBtn')}</span>
              </button>
            </div>
            {catchphrases.map((cp, idx) => (
              <div key={idx} className="grid grid-cols-[1fr_1fr_28px] gap-1.5 items-center">
                <input
                  type="text"
                  value={cp.source}
                  onChange={(e) => {
                    const next = [...catchphrases];
                    next[idx] = { ...cp, source: e.target.value };
                    setCatchphrases(next);
                  }}
                  placeholder={t('charCatchSourcePlaceholder')}
                  className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-primary outline-none ltr-isolated"
                />
                <input
                  type="text"
                  dir="rtl"
                  value={cp.target}
                  onChange={(e) => {
                    const next = [...catchphrases];
                    next[idx] = { ...cp, target: e.target.value };
                    setCatchphrases(next);
                  }}
                  placeholder={t('charCatchArabicPlaceholder')}
                  className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-[11px] text-studio-primary outline-none font-arabic"
                />
                <button
                  type="button"
                  onClick={() => setCatchphrases(catchphrases.filter((_, i) => i !== idx))}
                  className="p-1 text-studio-muted hover:text-rose-400"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            ))}
          </div>

          {/* Lock & Footer */}
          <div className="flex items-center justify-between pt-2 border-t border-obsidian-border">
            <button
              type="button"
              onClick={() => setIsLocked((v) => !v)}
              className={`flex items-center gap-1.5 px-3 py-1.5 rounded-md border text-xs font-medium transition-colors ${
                isLocked
                  ? 'bg-amber-950/40 border-amber-600/50 text-amber-300'
                  : 'bg-obsidian-hover border-obsidian-border text-studio-secondary'
              }`}
            >
              {isLocked ? <Lock className="w-3.5 h-3.5" /> : <Unlock className="w-3.5 h-3.5" />}
              <span>{isLocked ? t('charLockedState') : t('charUnlockedState')}</span>
            </button>

            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={onClose}
                className="px-4 py-1.5 rounded-md bg-obsidian-hover hover:bg-studio-elevated border border-obsidian-border text-studio-secondary text-xs"
              >
                {t('charCancelBtn')}
              </button>
              <button
                type="submit"
                disabled={isSaving}
                className="px-4 py-1.5 rounded-md bg-brand-primary hover:bg-brand-hover disabled:opacity-50 text-slate-950 font-bold text-xs flex items-center gap-1.5"
              >
                <Save className="w-3.5 h-3.5" />
                <span>{isSaving ? t('charSavingBtn') : t('charSaveBtn')}</span>
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>
  );
};
