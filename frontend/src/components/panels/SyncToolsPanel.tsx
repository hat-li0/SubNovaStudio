import React, { useEffect, useState } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useHistoryStore } from '../../store/historyStore';
import { useTaskStore, createTaskId } from '../../store/taskStore';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';
import { api } from '../../services/api';
import { AudioAutoSyncResponse } from '../../core/types';
import { Sliders, FastForward, Clock, Minimize2, Search, Replace, CheckCircle, AlertCircle, Crosshair, Scissors, Magnet, Loader2, Wand2 } from 'lucide-react';

export const SyncToolsPanel: React.FC = () => {
  const currentProject = useProjectStore((s) => s.currentProject);
  const setCues = useProjectStore((s) => s.setCues);
  const applyRegexReplace = useProjectStore((s) => s.applyRegexReplace);
  const sceneCutsMs = usePlayerStore((s) => s.sceneCutsMs);
  const sceneCutsMediaPath = usePlayerStore((s) => s.sceneCutsMediaPath);
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);

  // Scene Cut Detection & Snap state
  const [sceneThreshold, setSceneThreshold] = useState<number>(0.35);
  const [maxSnapMs, setMaxSnapMs] = useState<number>(180);
  const [leadOutMs, setLeadOutMs] = useState<number>(40);
  const [isDetectingScenes, setIsDetectingScenes] = useState(false);
  const [isSnappingScenes, setIsSnappingScenes] = useState(false);
  const [sceneCached, setSceneCached] = useState(false);

  const mediaPath = currentProject?.media_path ?? null;
  const activeSceneCuts = mediaPath && sceneCutsMediaPath === mediaPath ? sceneCutsMs : [];

  // Audio Auto-Sync state
  const [allowDrift, setAllowDrift] = useState<boolean>(true);
  const [isAutoSyncRunning, setIsAutoSyncRunning] = useState<boolean>(false);
  const [audioSyncResult, setAudioSyncResult] = useState<AudioAutoSyncResponse | null>(null);

  useEffect(() => {
    setAudioSyncResult(null);
  }, [currentProject?.id, mediaPath]);

  // Shift state
  const [shiftMs, setShiftMs] = useState<number>(500);

  // Linear drift state
  const [t1Orig, setT1Orig] = useState<number>(0);
  const [t1Target, setT1Target] = useState<number>(0);
  const [t2Orig, setT2Orig] = useState<number>(60000);
  const [t2Target, setT2Target] = useState<number>(60000);

  // Framerate state
  const [fromFps, setFromFps] = useState<number>(23.976);
  const [toFps, setToFps] = useState<number>(25.0);

  // Regex Find & Replace state
  const [findRegex, setFindRegex] = useState<string>('');
  const [replaceStr, setReplaceStr] = useState<string>('');
  const [targetField, setTargetField] = useState<'translated_text' | 'text'>('translated_text');

  // Status feedback
  const [statusMsg, setStatusMsg] = useState<{ text: string; isError: boolean } | null>(null);
  const [isApplying, setIsApplying] = useState(false);

  const showStatus = (text: string, isError = false) => {
    setStatusMsg({ text, isError });
    setTimeout(() => setStatusMsg(null), 5000);
  };

  const handleShift = async (direction: 1 | -1) => {
    if (!currentProject || isApplying) return;
    if (isNaN(shiftMs) || shiftMs === 0) {
      showStatus(locale === 'ar' ? 'يجب أن تكون مدة الإزاحة أكبر من 0 مللي ثانية' : 'Shift duration must be greater than 0 ms', true);
      return;
    }
    const delta = Math.abs(shiftMs) * direction;
    setIsApplying(true);
    const taskId = createTaskId('sync');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'sync_operation',
      title: t('syncShiftTitle'),
      stage: t('syncShiftStage'),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const res = await api.shiftTime(currentProject.id, delta);
      setCues(res.cues);
      useTaskStore.getState().completeTask(taskId, t('syncShiftDone'), 600);
      showStatus(
        locale === 'ar'
          ? `تمت إزاحة التوقيت بمقدار ${delta > 0 ? '+' : ''}${delta}ms بنجاح`
          : `Time shifted by ${delta > 0 ? '+' : ''}${delta}ms successfully`
      );
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e.message);
      showStatus(
        locale === 'ar' ? `فشلت الإزاحة: ${e.message}` : `Shift failed: ${e.message}`,
        true
      );
    } finally {
      setIsApplying(false);
    }
  };

  const handleLinearDrift = async () => {
    if (!currentProject || isApplying) return;
    if (t1Orig === t2Orig) {
      showStatus(
        locale === 'ar'
          ? 'لا يمكن أن تشترك نقطتا الارتكاز في نفس الطابع الزمني (t1Orig == t2Orig)'
          : 'Anchor points cannot share the same timestamp (t1Orig == t2Orig)',
        true
      );
      return;
    }
    setIsApplying(true);
    const taskId = createTaskId('sync');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'sync_operation',
      title: t('syncDriftTitle'),
      stage: t('syncDriftStage'),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const res = await api.linearDriftSync(currentProject.id, t1Orig, t1Target, t2Orig, t2Target);
      setCues(res.cues);
      useTaskStore.getState().completeTask(taskId, t('syncDriftDone'), 600);
      showStatus(
        locale === 'ar'
          ? 'تم تطبيق تصحيح الانجراف الخطي بنقطتين بنجاح!'
          : '2-Point Linear Drift Correction applied successfully!'
      );
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e.message);
      showStatus(
        locale === 'ar' ? `فشل تصحيح الانجراف: ${e.message}` : `Drift sync failed: ${e.message}`,
        true
      );
    } finally {
      setIsApplying(false);
    }
  };

  const handleFramerate = async () => {
    if (!currentProject || isApplying) return;
    if (isNaN(fromFps) || isNaN(toFps) || fromFps <= 0 || toFps <= 0) {
      showStatus(
        locale === 'ar'
          ? 'يجب أن تكون قيم معدل الإطارات أكبر من 0'
          : 'Framerate values must be strictly greater than 0',
        true
      );
      return;
    }
    setIsApplying(true);
    const taskId = createTaskId('sync');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'sync_operation',
      title: t('syncFpsTitle'),
      stage: t('syncFpsStage', { from: fromFps, to: toFps }),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const res = await api.convertFramerate(currentProject.id, fromFps, toFps);
      setCues(res.cues);
      useTaskStore.getState().completeTask(taskId, t('syncFpsDone'), 600);
      showStatus(
        locale === 'ar'
          ? `تم التحويل من ${fromFps} FPS إلى ${toFps} FPS!`
          : `Converted from ${fromFps} FPS to ${toFps} FPS!`
      );
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e.message);
      showStatus(
        locale === 'ar'
          ? `فشل تحويل معدل الإطارات: ${e.message}`
          : `Framerate conversion failed: ${e.message}`,
        true
      );
    } finally {
      setIsApplying(false);
    }
  };

  const handleMinGap = async () => {
    if (!currentProject || isApplying) return;
    setIsApplying(true);
    const taskId = createTaskId('sync');
    useTaskStore.getState().startTask({
      id: taskId,
      kind: 'sync_operation',
      title: t('syncMinGapTitle'),
      stage: t('syncMinGapStage'),
      percent: null,
      mode: 'modal',
      cancellable: false,
    });
    try {
      await useProjectStore.getState().flushPendingSave();
      const res = await api.enforceMinGap(currentProject.id, 80);
      setCues(res.cues);
      useTaskStore.getState().completeTask(taskId, t('syncMinGapDone'), 600);
      showStatus(
        locale === 'ar'
          ? 'تم فرض الفاصل الزمني الأدنى القياسي (80ms) بين جميع الأسطر!'
          : 'Enforced broadcast standard 80ms minimum gap between all cues!'
      );
    } catch (e: any) {
      useTaskStore.getState().failTask(taskId, e.message);
      showStatus(
        locale === 'ar'
          ? `فشل فرض الفاصل الزمني الأدنى: ${e.message}`
          : `Min gap enforcement failed: ${e.message}`,
        true
      );
    } finally {
      setIsApplying(false);
    }
  };

  const handleDetectSceneCuts = async () => {
    if (!mediaPath || isDetectingScenes) return;
    setIsDetectingScenes(true);
    try {
      const res = await api.detectSceneCuts({
        media_path: mediaPath,
        threshold: sceneThreshold,
      });
      usePlayerStore.getState().setSceneCuts(mediaPath, res.cuts_ms);
      setSceneCached(Boolean(res.cached));
      showStatus(t('sceneCutsCount', { count: res.cuts_ms.length }));
    } catch (e: any) {
      showStatus(e?.message || t('taskFailed'), true);
    } finally {
      setIsDetectingScenes(false);
    }
  };

  const handleSnapToSceneCuts = async () => {
    if (!currentProject || activeSceneCuts.length === 0 || isSnappingScenes || isApplying) return;
    setIsSnappingScenes(true);
    try {
      await useProjectStore.getState().flushPendingSave();
      useHistoryStore.getState().pushState(useProjectStore.getState().cues);
      const res = await api.snapToSceneCuts({
        project_id: currentProject.id,
        cuts_ms: activeSceneCuts,
        max_snap_ms: maxSnapMs,
        lead_out_ms: leadOutMs,
        respect_locked: true,
      });
      setCues(res.cues, false);
      showStatus(t('sceneSnapDone', { count: res.snapped_cues }));
    } catch (e: any) {
      showStatus(e?.message || t('taskFailed'), true);
    } finally {
      setIsSnappingScenes(false);
    }
  };

  const handleAudioAutoSync = async (dryRun: boolean) => {
    if (!currentProject || !mediaPath || isAutoSyncRunning || isApplying) return;
    setIsAutoSyncRunning(true);
    try {
      await useProjectStore.getState().flushPendingSave();
      if (!dryRun) {
        useHistoryStore.getState().pushState(useProjectStore.getState().cues);
      }
      const res = await api.audioAutoSync({
        project_id: currentProject.id,
        media_path: mediaPath,
        allow_drift: allowDrift,
        dry_run: dryRun,
      });
      setAudioSyncResult(res);
      if (!dryRun) {
        if (Array.isArray(res.cues) && res.cues.length > 0) {
          setCues(res.cues, false);
        }
        const msg = t('audioSyncAppliedToast', { count: res.updated_cues });
        showStatus(msg);
        useToastStore.getState().addToast('success', msg);
      }
    } catch (e: any) {
      showStatus(e?.message || t('taskFailed'), true);
    } finally {
      setIsAutoSyncRunning(false);
    }
  };

  const handleFindReplace = () => {
    if (!findRegex) return;
    try {
      new RegExp(findRegex);
    } catch (e: any) {
      showStatus(
        locale === 'ar' ? `صيغة تعبير نمطي غير صالحة: ${e.message}` : `Invalid regex syntax: ${e.message}`,
        true
      );
      return;
    }
    applyRegexReplace(findRegex, replaceStr, targetField);
    showStatus(locale === 'ar' ? 'تم تنفيذ البحث والاستبدال' : 'Find & Replace executed');
  };

  return (
    <div className="flex flex-col h-full bg-obsidian-card p-4 text-xs text-slate-300 gap-4 overflow-y-auto select-none">
      <div className="flex items-center gap-1.5 font-semibold text-slate-200 border-b border-obsidian-border pb-2">
        <Sliders className="w-4 h-4 text-indigo-400" />
        <span>{locale === 'ar' ? 'أدوات التوقيت والمزامنة' : 'Timing & Synchronization Suite'}</span>
      </div>

      {/* Status Alert Banner */}
      {statusMsg && (
        <div
          className={`p-2 rounded flex items-center gap-2 text-xs border ${
            statusMsg.isError
              ? 'bg-rose-950/70 border-rose-800/60 text-rose-300'
              : 'bg-emerald-950/70 border-emerald-800/60 text-emerald-300'
          }`}
        >
          {statusMsg.isError ? <AlertCircle className="w-3.5 h-3.5 shrink-0" /> : <CheckCircle className="w-3.5 h-3.5 shrink-0" />}
          <span>{statusMsg.text}</span>
        </div>
      )}

      {/* 0. Audio Auto-Sync */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2.5">
        <div className="flex items-center justify-between gap-2">
          <span className="font-semibold text-slate-300 flex items-center gap-1.5">
            <Wand2 className="w-3.5 h-3.5 text-emerald-400" />
            <span>{t('audioSyncTitle')}</span>
          </span>
          {audioSyncResult && (() => {
            const confPct =
              audioSyncResult.confidence <= 1
                ? Math.round(audioSyncResult.confidence * 100)
                : Math.round(audioSyncResult.confidence);
            const badgeCls =
              confPct >= 70
                ? 'bg-emerald-950/70 border-emerald-700/50 text-emerald-300'
                : confPct >= 40
                ? 'bg-amber-950/70 border-amber-700/50 text-amber-300'
                : 'bg-rose-950/70 border-rose-700/50 text-rose-300';
            return (
              <span className={`px-1.5 py-0.5 rounded border text-[10px] font-semibold tabular-nums ${badgeCls}`}>
                {t('audioSyncConfidenceLabel')}: {confPct}%
              </span>
            );
          })()}
        </div>

        {!mediaPath ? (
          <p className="text-[11px] text-slate-500">{t('audioSyncNoMedia')}</p>
        ) : (
          <>
            <label className="inline-flex items-center gap-2 text-[11px] text-slate-300 cursor-pointer">
              <input
                type="checkbox"
                checked={allowDrift}
                onChange={(e) => setAllowDrift(e.target.checked)}
                disabled={isAutoSyncRunning}
                className="rounded border-obsidian-border bg-obsidian-hover accent-emerald-500 cursor-pointer"
              />
              <span>{t('audioSyncAllowDrift')}</span>
            </label>

            {audioSyncResult && (
              <div className="grid grid-cols-2 gap-2 p-2 rounded bg-obsidian-card border border-obsidian-border text-[11px]">
                <div className="flex flex-col gap-0.5">
                  <span className="text-[10px] text-slate-500">{t('audioSyncOffsetLabel')}</span>
                  <span className="font-mono text-slate-100 tabular-nums ltr-isolated text-start">
                    {audioSyncResult.offset_ms >= 0 ? '+' : ''}
                    {Math.round(audioSyncResult.offset_ms)} ms
                  </span>
                </div>
                <div className="flex flex-col gap-0.5">
                  <span className="text-[10px] text-slate-500">{t('audioSyncDriftLabel')}</span>
                  <span className="font-mono text-slate-100 tabular-nums ltr-isolated text-start">
                    {audioSyncResult.drift_scale.toFixed(5)}x
                  </span>
                </div>
              </div>
            )}

            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => handleAudioAutoSync(true)}
                disabled={isAutoSyncRunning || isApplying || !currentProject}
                className="py-1.5 rounded bg-obsidian-hover hover:bg-slate-800 border border-obsidian-border text-slate-200 font-medium transition-colors text-xs flex items-center justify-center gap-1.5 disabled:opacity-40"
              >
                {isAutoSyncRunning && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                <span>{isAutoSyncRunning ? t('audioSyncRunning') : t('audioSyncPreviewBtn')}</span>
              </button>
              <button
                type="button"
                onClick={() => handleAudioAutoSync(false)}
                disabled={isAutoSyncRunning || isApplying || !currentProject}
                className="py-1.5 rounded bg-emerald-600 hover:bg-emerald-500 text-white font-medium transition-colors text-xs flex items-center justify-center gap-1.5 disabled:opacity-40"
              >
                {isAutoSyncRunning ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Wand2 className="w-3.5 h-3.5" />
                )}
                <span>{t('audioSyncApplyBtn')}</span>
              </button>
            </div>
          </>
        )}
      </div>

      {/* 1. Global Time Shift */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2">
        <span className="font-semibold text-slate-300 flex items-center gap-1">
          <Clock className="w-3.5 h-3.5 text-indigo-400" />
          <span>{locale === 'ar' ? 'إزاحة التوقيت الشاملة' : 'Global Time Shift'}</span>
        </span>
        <div className="flex items-center gap-2">
          <input
            type="number"
            min={1}
            value={shiftMs}
            onChange={(e) => setShiftMs(Math.max(1, parseInt(e.target.value) || 0))}
            className="w-24 bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
          />
          <span className="text-slate-500 font-mono">ms</span>
          <div className="flex items-center gap-1.5 ml-auto">
            <button
              onClick={() => handleShift(-1)}
              disabled={isApplying}
              className="px-2.5 py-1 rounded bg-obsidian-hover hover:bg-slate-800 text-slate-200 border border-obsidian-border font-mono transition-colors disabled:opacity-50"
            >
              - {shiftMs}ms
            </button>
            <button
              onClick={() => handleShift(1)}
              disabled={isApplying}
              className="px-2.5 py-1 rounded bg-obsidian-hover hover:bg-slate-800 text-slate-200 border border-obsidian-border font-mono transition-colors disabled:opacity-50"
            >
              + {shiftMs}ms
            </button>
          </div>
        </div>
      </div>

      {/* 2. 2-Point Linear Drift Sync */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2">
        <span className="font-semibold text-slate-300 flex items-center gap-1">
          <FastForward className="w-3.5 h-3.5 text-indigo-400" />
          <span>{locale === 'ar' ? 'تصحيح الانجراف الخطي بنقطتين' : '2-Point Linear Drift Correction'}</span>
        </span>
        <p className="text-[10px] text-slate-500">
          {locale === 'ar'
            ? 'يُعيد تحجيم ومحاذاة التوقيت عند انحراف الحوار باستخدام نقطتي ارتكاز.'
            : 'Scales and aligns timestamps across dialogue drift using two anchor points.'}
        </p>
        <div className="grid grid-cols-2 gap-2 text-[11px]">
          <div>
            <label className="text-[10px] text-slate-500 mb-0.5 block">{locale === 'ar' ? 'النقطة 1 الأصلية (مللي ثانية)' : 'Pt 1 Orig (ms)'}</label>
            <input
              type="number"
              value={t1Orig}
              onChange={(e) => setT1Orig(parseInt(e.target.value) || 0)}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
            />
          </div>
          <div>
            <div className="flex items-center justify-between mb-0.5">
              <label className="text-[10px] text-slate-500">{t('syncPoint1Target')}</label>
              <button
                type="button"
                onClick={() => setT1Target(Math.round(usePlayerStore.getState().currentTimeMs))}
                className="text-[9px] text-brand-primary hover:underline flex items-center gap-0.5"
                title={t('syncCaptureTitle')}
              >
                <Crosshair className="w-2.5 h-2.5" />
                <span>{t('syncCaptureBtn')}</span>
              </button>
            </div>
            <input
              type="number"
              value={t1Target}
              onChange={(e) => setT1Target(parseInt(e.target.value) || 0)}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
            />
          </div>
          <div>
            <label className="text-[10px] text-slate-500 mb-0.5 block">{locale === 'ar' ? 'النقطة 2 الأصلية (مللي ثانية)' : 'Pt 2 Orig (ms)'}</label>
            <input
              type="number"
              value={t2Orig}
              onChange={(e) => setT2Orig(parseInt(e.target.value) || 0)}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
            />
          </div>
          <div>
            <div className="flex items-center justify-between mb-0.5">
              <label className="text-[10px] text-slate-500">{t('syncPoint2Target')}</label>
              <button
                type="button"
                onClick={() => setT2Target(Math.round(usePlayerStore.getState().currentTimeMs))}
                className="text-[9px] text-brand-primary hover:underline flex items-center gap-0.5"
                title={t('syncCaptureTitle')}
              >
                <Crosshair className="w-2.5 h-2.5" />
                <span>{t('syncCaptureBtn')}</span>
              </button>
            </div>
            <input
              type="number"
              value={t2Target}
              onChange={(e) => setT2Target(parseInt(e.target.value) || 0)}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
            />
          </div>
        </div>
        <button
          onClick={handleLinearDrift}
          disabled={isApplying}
          className="w-full py-1.5 rounded bg-indigo-600 hover:bg-indigo-500 text-white font-medium transition-colors text-xs mt-1 disabled:opacity-50"
        >
          {locale === 'ar' ? 'تطبيق تصحيح الانجراف الخطي' : 'Apply Linear Drift Correction'}
        </button>
      </div>

      {/* 3. Framerate Conversion */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2">
        <span className="font-semibold text-slate-300">{locale === 'ar' ? 'تحويل معدل الإطارات (FPS)' : 'Framerate (FPS) Conversion'}</span>
        <div className="grid grid-cols-2 gap-2">
          <div>
            <label className="text-[10px] text-slate-500 mb-0.5 block">{locale === 'ar' ? 'من FPS' : 'From FPS'}</label>
            <select
              value={fromFps}
              onChange={(e) => setFromFps(parseFloat(e.target.value))}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 outline-none text-xs"
            >
              <option value="23.976">23.976 FPS</option>
              <option value="24.0">24.0 FPS</option>
              <option value="25.0">25.0 FPS</option>
              <option value="29.97">29.97 FPS</option>
              <option value="30.0">30.0 FPS</option>
            </select>
          </div>
          <div>
            <label className="text-[10px] text-slate-500 mb-0.5 block">{locale === 'ar' ? 'إلى FPS المستهدف' : 'To Target FPS'}</label>
            <select
              value={toFps}
              onChange={(e) => setToFps(parseFloat(e.target.value))}
              className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 outline-none text-xs"
            >
              <option value="25.0">25.0 FPS (PAL / TV)</option>
              <option value="23.976">{locale === 'ar' ? '23.976 FPS (سينما)' : '23.976 FPS (Cinema)'}</option>
              <option value="24.0">24.0 FPS</option>
              <option value="29.97">29.97 FPS (NTSC)</option>
            </select>
          </div>
        </div>
        <button
          onClick={handleFramerate}
          disabled={isApplying}
          className="w-full py-1.5 rounded bg-obsidian-hover hover:bg-slate-800 border border-obsidian-border text-slate-200 font-medium transition-colors text-xs disabled:opacity-50"
        >
          {locale === 'ar' ? 'تحويل معدل الإطارات' : 'Convert Framerate'}
        </button>
      </div>

      {/* 4. Minimum Gap Enforcement */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2">
        <div className="flex items-center justify-between">
          <span className="font-semibold text-slate-300 flex items-center gap-1">
            <Minimize2 className="w-3.5 h-3.5 text-indigo-400" />
            <span>{locale === 'ar' ? 'فرض أقل فاصل زمني' : 'Enforce Minimum Gap'}</span>
          </span>
          <span className="text-[10px] text-indigo-400 font-mono">{locale === 'ar' ? '80ms قياسي' : '80ms Standard'}</span>
        </div>
        <p className="text-[10px] text-slate-500">
          {locale === 'ar'
            ? 'يضمن فاصلاً فارغاً بمقدار إطارين (80ms) بين الأسطر المتجاورة لمنع الوميض البصري.'
            : 'Guarantees a 2-frame (80ms) blank gap between adjacent cues to prevent visual flickering.'}
        </p>
        <button
          onClick={handleMinGap}
          disabled={isApplying}
          className="w-full py-1.5 rounded bg-obsidian-hover hover:bg-slate-800 border border-obsidian-border text-slate-200 font-medium transition-colors text-xs disabled:opacity-50"
        >
          {locale === 'ar' ? 'فرض فاصل زمني أدنى 80ms' : 'Enforce 80ms Minimum Gap'}
        </button>
      </div>

      {/* 4.5. Scene Cut Detection & Snap */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2.5">
        <div className="flex items-center justify-between gap-2">
          <span className="font-semibold text-slate-300 flex items-center gap-1.5">
            <Scissors className="w-3.5 h-3.5 text-amber-400" />
            <span>{t('sceneCutsTitle')}</span>
          </span>
          <div className="flex items-center gap-1.5">
            {activeSceneCuts.length > 0 && (
              <span className="px-1.5 py-0.5 rounded bg-amber-950/70 border border-amber-700/50 text-amber-300 text-[10px] font-medium tabular-nums">
                {t('sceneCutsCount', { count: activeSceneCuts.length })}
              </span>
            )}
            {sceneCached && activeSceneCuts.length > 0 && (
              <span className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border text-slate-400 text-[10px]">
                {t('sceneCachedBadge')}
              </span>
            )}
          </div>
        </div>

        {!mediaPath ? (
          <p className="text-[11px] text-slate-500">{t('sceneNoMedia')}</p>
        ) : (
          <>
            <div className="flex flex-col gap-1">
              <div className="flex items-center justify-between text-[10px] text-slate-400">
                <label htmlFor="scene-threshold-slider">{t('sceneThresholdLabel')}</label>
                <span className="font-mono text-amber-300 tabular-nums">{sceneThreshold.toFixed(2)}</span>
              </div>
              <input
                id="scene-threshold-slider"
                type="range"
                min={0.15}
                max={0.7}
                step={0.01}
                value={sceneThreshold}
                onChange={(e) => setSceneThreshold(parseFloat(e.target.value))}
                className="w-full accent-amber-500 cursor-pointer"
              />
            </div>

            <button
              type="button"
              onClick={handleDetectSceneCuts}
              disabled={isDetectingScenes}
              className="w-full py-1.5 rounded bg-amber-600/20 hover:bg-amber-600/30 border border-amber-500/40 text-amber-200 font-medium transition-colors text-xs flex items-center justify-center gap-1.5 disabled:opacity-50"
            >
              {isDetectingScenes ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Scissors className="w-3.5 h-3.5" />
              )}
              <span>{isDetectingScenes ? t('sceneDetecting') : t('sceneDetectBtn')}</span>
            </button>

            <div className="grid grid-cols-2 gap-2 text-[11px]">
              <div>
                <label className="text-[10px] text-slate-500 mb-0.5 block">{t('sceneMaxSnapMs')}</label>
                <input
                  type="number"
                  min={20}
                  max={1000}
                  value={maxSnapMs}
                  onChange={(e) => setMaxSnapMs(Math.max(20, parseInt(e.target.value) || 180))}
                  className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none tabular-nums"
                />
              </div>
              <div>
                <label className="text-[10px] text-slate-500 mb-0.5 block">{t('sceneLeadOutMs')}</label>
                <input
                  type="number"
                  min={0}
                  max={500}
                  value={leadOutMs}
                  onChange={(e) => setLeadOutMs(Math.max(0, parseInt(e.target.value) || 0))}
                  className="w-full bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none tabular-nums"
                />
              </div>
            </div>

            <button
              type="button"
              onClick={handleSnapToSceneCuts}
              disabled={isSnappingScenes || isApplying || activeSceneCuts.length === 0 || !currentProject}
              className="w-full py-1.5 rounded bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-medium transition-colors text-xs flex items-center justify-center gap-1.5"
            >
              {isSnappingScenes ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Magnet className="w-3.5 h-3.5" />
              )}
              <span>{t('sceneSnapBtn')}</span>
            </button>
          </>
        )}
      </div>

      {/* 5. Regex Find & Replace */}
      <div className="bg-obsidian-canvas p-3 rounded-md border border-obsidian-border flex flex-col gap-2 mt-auto">
        <span className="font-semibold text-slate-300 flex items-center gap-1">
          <Search className="w-3.5 h-3.5 text-indigo-400" />
          <span>{locale === 'ar' ? 'بحث واستبدال بالتعابير النمطية' : 'Regex Find & Replace'}</span>
        </span>
        <div className="flex gap-2">
          <input
            type="text"
            value={findRegex}
            onChange={(e) => setFindRegex(e.target.value)}
            placeholder={locale === 'ar' ? 'نمط البحث...' : 'Regex pattern...'}
            className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
          />
          <input
            type="text"
            value={replaceStr}
            onChange={(e) => setReplaceStr(e.target.value)}
            placeholder={locale === 'ar' ? 'النص البديل...' : 'Replacement...'}
            className="flex-1 bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-200 font-mono text-xs outline-none"
          />
        </div>
        <div className="flex items-center justify-between">
          <select
            value={targetField}
            onChange={(e) => setTargetField(e.target.value as any)}
            className="bg-obsidian-hover border border-obsidian-border rounded px-2 py-1 text-slate-300 text-[11px] outline-none"
          >
            <option value="translated_text">{locale === 'ar' ? 'النص المترجم (العربية)' : 'Translated Text (Arabic)'}</option>
            <option value="text">{locale === 'ar' ? 'النص الأصلي' : 'Original Text'}</option>
          </select>
          <button
            onClick={handleFindReplace}
            disabled={!findRegex}
            className="px-3 py-1 rounded bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-medium flex items-center gap-1 transition-colors text-xs"
          >
            <Replace className="w-3 h-3" />
            <span>{t('replaceAll')}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
