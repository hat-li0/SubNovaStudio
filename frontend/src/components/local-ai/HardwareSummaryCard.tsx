import React from 'react';
import {
  Cpu,
  HardDrive,
  Laptop,
  MemoryStick,
  Monitor,
  RefreshCw,
  Zap,
} from 'lucide-react';
import type {
  BackendKind,
  HardwareCapabilities,
} from '../../core/localAiTypes';
import { useI18nStore } from '../../store/i18nStore';

export interface HardwareSummaryCardProps {
  hardware: HardwareCapabilities | null;
  loading?: boolean;
  preferCuda: boolean;
  activeBackend?: BackendKind;
  onToggleCuda?: (enabled: boolean) => void;
  onRefresh?: () => void;
  cudaToggleDisabled?: boolean;
  compact?: boolean;
}

function formatGbFromMb(mb: number): string {
  if (!Number.isFinite(mb) || mb <= 0) {
    return '0.0 GB';
  }
  const gb = mb / 1024;
  return `${gb.toFixed(gb >= 100 ? 0 : 1)} GB`;
}

function getBackendMeta(backend: BackendKind): {
  label: string;
  classes: string;
} {
  switch (backend) {
    case 'cuda':
      return {
        label: 'CUDA',
        classes:
          'border-signal-emerald/40 bg-signal-emerald/10 text-signal-emerald',
      };
    case 'vulkan':
      return {
        label: 'Vulkan',
        classes: 'border-signal-cyan/40 bg-signal-cyan/10 text-signal-cyan',
      };
    case 'cpu_avx2':
      return {
        label: 'CPU AVX2',
        classes: 'border-brand-primary/40 bg-brand-primary/10 text-brand-primary',
      };
    case 'cpu_no_avx':
    default:
      return {
        label: 'CPU',
        classes: 'border-studio-border-strong bg-studio-hover text-studio-secondary',
      };
  }
}

export const HardwareSummaryCard: React.FC<HardwareSummaryCardProps> = ({
  hardware,
  loading = false,
  preferCuda,
  activeBackend,
  onToggleCuda,
  onRefresh,
  cudaToggleDisabled = false,
  compact = false,
}) => {
  const { locale } = useI18nStore();
  const isAr = locale === 'ar';
  const resolvedActiveBackend: BackendKind =
    activeBackend ??
    (hardware
      ? preferCuda && hardware.cuda_available
        ? 'cuda'
        : !preferCuda && hardware.recommended_backend === 'cuda'
          ? 'vulkan'
          : hardware.recommended_backend
      : 'cpu_avx2');

  const backendMeta = getBackendMeta(resolvedActiveBackend);
  const primaryGpu = hardware?.primary_gpu ?? null;
  const isCpuOnly = !hardware || hardware.is_cpu_only || !primaryGpu;
  const lowDisk = hardware ? hardware.free_disk_mb < 8192 : false;

  return (
    <section
      aria-label={isAr ? 'ملخص عتاد الجهاز' : 'Hardware summary'}
      className={`rounded-xl border border-obsidian-border bg-obsidian-card ${
        compact ? 'p-4' : 'p-5'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-obsidian-hover text-brand-primary">
            {isCpuOnly ? (
              <Cpu className="h-5 w-5" aria-hidden="true" />
            ) : (
              <Monitor className="h-5 w-5" aria-hidden="true" />
            )}
          </div>
          <div>
            <h3 className="text-base font-semibold text-studio-primary">
              {isAr ? 'قدرات الجهاز والعتاد' : 'Hardware & Capabilities'}
            </h3>
            <p className="text-xs text-studio-secondary">
              {isAr
                ? 'تحليل تلقائي للبطاقة الرسومية والذاكرة لاختيار المحرك الأنسب'
                : 'Automatic GPU and memory detection to pick the best engine'}
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          {hardware && (
            <span
              className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs font-semibold ${backendMeta.classes}`}
              title={
                isAr
                  ? 'الواجهة الرسومية أو الحسابية النشطة'
                  : 'Active graphics or compute backend'
              }
            >
              <Zap className="h-3.5 w-3.5" aria-hidden="true" />
              <span className="ltr-isolated">{backendMeta.label}</span>
            </span>
          )}

          {onRefresh && (
            <button
              type="button"
              onClick={onRefresh}
              disabled={loading}
              aria-label={isAr ? 'إعادة فحص العتاد' : 'Re-scan hardware'}
              className="inline-flex items-center gap-1.5 rounded-lg border border-studio-border bg-studio-hover px-2.5 py-1.5 text-xs font-medium text-studio-primary transition-colors duration-150 hover:border-studio-border-strong disabled:cursor-not-allowed disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`}
                aria-hidden="true"
              />
              <span>{isAr ? 'إعادة الفحص' : 'Re-scan'}</span>
            </button>
          )}
        </div>
      </div>

      {loading && !hardware ? (
        <div className="mt-4 space-y-3" aria-busy="true">
          <div className="h-12 rounded-lg bg-obsidian-hover/80 animate-pulse" />
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <div className="h-14 rounded-lg bg-obsidian-hover/60 animate-pulse" />
            <div className="h-14 rounded-lg bg-obsidian-hover/60 animate-pulse" />
            <div className="h-14 rounded-lg bg-obsidian-hover/60 animate-pulse" />
            <div className="h-14 rounded-lg bg-obsidian-hover/60 animate-pulse" />
          </div>
        </div>
      ) : hardware ? (
        <div className="mt-4 space-y-4">
          {/* Primary GPU or CPU-only row */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-y border-obsidian-border py-3">
            <div className="min-w-0 flex-1">
              <div className="text-xs text-studio-secondary">
                {isCpuOnly
                  ? isAr
                    ? 'وضع التشغيل'
                    : 'Run mode'
                  : isAr
                    ? 'البطاقة الرسومية الأساسية'
                    : 'Primary GPU'}
              </div>
              {isCpuOnly ? (
                <div className="mt-0.5 flex flex-wrap items-center gap-2">
                  <span className="inline-flex items-center gap-1.5 rounded-md border border-brand-primary/35 bg-brand-primary/10 px-2 py-0.5 text-xs font-semibold text-brand-primary">
                    {isAr ? (
                      <>
                        <span>المعالج فقط</span>
                        <span className="ltr-isolated">CPU</span>
                      </>
                    ) : (
                      <span className="ltr-isolated">CPU Only</span>
                    )}
                  </span>
                  <span className="text-xs text-studio-secondary">
                    {isAr
                      ? 'لم يتم اكتشاف بطاقة رسومية متوافقة'
                      : 'No compatible GPU detected'}
                  </span>
                </div>
              ) : (
                <div className="mt-0.5 flex flex-wrap items-center gap-2">
                  <span className="ltr-isolated truncate text-sm font-semibold text-studio-primary">
                    {primaryGpu.name}
                  </span>
                  <span className="text-xs text-studio-secondary">
                    {primaryGpu.is_discrete
                      ? isAr
                        ? 'بطاقة منفصلة'
                        : 'Discrete GPU'
                      : isAr
                        ? 'بطاقة مدمجة'
                        : 'Integrated GPU'}
                  </span>
                </div>
              )}
            </div>

            {hardware.is_hybrid_laptop && (
              <span className="inline-flex items-center gap-1.5 rounded-md border border-signal-cyan/35 bg-signal-cyan/10 px-2.5 py-1 text-xs font-medium text-signal-cyan">
                <Laptop className="h-3.5 w-3.5" aria-hidden="true" />
                <span>{isAr ? 'حاسوب محمول هجين' : 'Hybrid laptop'}</span>
              </span>
            )}
          </div>

          {/* Metrics Grid */}
          <dl className="grid grid-cols-2 gap-x-4 gap-y-3 sm:grid-cols-4">
            <div>
              <dt className="flex items-center gap-1.5 text-xs text-studio-secondary">
                <Monitor className="h-3.5 w-3.5 text-studio-secondary" aria-hidden="true" />
                <span>{isAr ? 'ذاكرة الرسوميات' : 'GPU memory'}</span>
              </dt>
              <dd className="mt-1 text-sm font-semibold text-studio-primary">
                {primaryGpu && primaryGpu.dedicated_vram_mb > 0 ? (
                  <span className="ltr-isolated tabular-nums">
                    {formatGbFromMb(primaryGpu.dedicated_vram_mb)}
                  </span>
                ) : primaryGpu && primaryGpu.shared_system_mb > 0 ? (
                  <span className="inline-flex items-baseline gap-1">
                    <span className="ltr-isolated tabular-nums">
                      {formatGbFromMb(primaryGpu.shared_system_mb)}
                    </span>
                    <span className="text-xs font-normal text-studio-secondary">
                      {isAr ? 'مشتركة' : 'shared'}
                    </span>
                  </span>
                ) : (
                  <span className="text-studio-secondary">
                    {isAr ? 'غير متاحة' : 'N/A'}
                  </span>
                )}
              </dd>
            </div>

            <div>
              <dt className="flex items-center gap-1.5 text-xs text-studio-secondary">
                <MemoryStick
                  className="h-3.5 w-3.5 text-studio-secondary"
                  aria-hidden="true"
                />
                <span>{isAr ? 'ذاكرة النظام' : 'System RAM'}</span>
              </dt>
              <dd className="mt-1 text-sm font-semibold text-studio-primary">
                <span className="ltr-isolated tabular-nums">
                  {formatGbFromMb(hardware.available_ram_mb)} /{' '}
                  {formatGbFromMb(hardware.total_ram_mb)}
                </span>
              </dd>
            </div>

            <div>
              <dt className="flex items-center gap-1.5 text-xs text-studio-secondary">
                <Zap className="h-3.5 w-3.5 text-brand-primary" aria-hidden="true" />
                <span>
                  {isAr ? 'الذاكرة المتاحة للمحرك' : 'Usable engine memory'}
                </span>
              </dt>
              <dd className="mt-1 text-sm font-semibold text-brand-primary">
                <span className="ltr-isolated tabular-nums">
                  {formatGbFromMb(hardware.usable_memory_mb)}
                </span>
              </dd>
            </div>

            <div>
              <dt className="flex items-center gap-1.5 text-xs text-studio-secondary">
                <Cpu className="h-3.5 w-3.5 text-studio-secondary" aria-hidden="true" />
                <span>{isAr ? 'المعالج والتعليمات' : 'CPU & instructions'}</span>
              </dt>
              <dd className="mt-1 flex flex-wrap items-center gap-1.5 text-sm font-semibold text-studio-primary">
                <span className="tabular-nums">{hardware.cpu_cores}</span>
                <span className="text-xs font-normal text-studio-secondary">
                  {isAr
                    ? 'نواة'
                    : hardware.cpu_cores === 1
                      ? 'core'
                      : 'cores'}
                </span>
                <span
                  className={`ltr-isolated rounded px-1.5 py-0.5 text-xs font-medium ${
                    hardware.has_avx2
                      ? 'bg-signal-emerald/15 text-signal-emerald'
                      : 'bg-obsidian-hover text-studio-secondary'
                  }`}
                >
                  {hardware.has_avx2 ? 'AVX2' : 'No AVX2'}
                </span>
              </dd>
            </div>
          </dl>

          {/* Disk space footer line */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-obsidian-border pt-3 text-xs">
            <div className="flex items-center gap-1.5 text-studio-secondary">
              <HardDrive className="h-3.5 w-3.5" aria-hidden="true" />
              <span>
                {isAr ? 'المساحة الحرة على القرص:' : 'Free disk space:'}
              </span>
              <span
                className={`ltr-isolated tabular-nums font-semibold ${
                  lowDisk ? 'text-signal-rose' : 'text-studio-primary'
                }`}
              >
                {formatGbFromMb(hardware.free_disk_mb)}
              </span>
            </div>
            {lowDisk && (
              <span className="text-signal-rose">
                {isAr
                  ? 'المساحة الحرة منخفضة وقد لا تكفي لتنزيل النماذج الكبيرة'
                  : 'Free disk space is low and may not fit large models'}
              </span>
            )}
          </div>

          {/* Optional CUDA Toggle ONLY when cuda_available is true */}
          {hardware.cuda_available && onToggleCuda && (
            <div className="flex items-center justify-between gap-4 rounded-lg border border-obsidian-border bg-obsidian-canvas/60 px-3.5 py-3">
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-1.5 text-sm font-medium text-studio-primary">
                  {isAr ? (
                    <>
                      <span>تفعيل تسريع</span>
                      <span className="ltr-isolated font-semibold text-signal-emerald">
                        CUDA
                      </span>
                      <span className="text-xs font-normal text-studio-secondary">
                        (اختياري)
                      </span>
                    </>
                  ) : (
                    <>
                      <span>Enable</span>
                      <span className="ltr-isolated font-semibold text-signal-emerald">
                        CUDA
                      </span>
                      <span>acceleration</span>
                      <span className="text-xs font-normal text-studio-secondary">
                        (optional)
                      </span>
                    </>
                  )}
                </div>
                <p className={`${isAr ? 'arabic-text ' : ''}mt-0.5 text-xs text-studio-secondary`}>
                  {isAr ? (
                    <>
                      الوضع التلقائي يختار{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        CUDA
                      </span>{' '}
                      لبطاقات{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        NVIDIA
                      </span>{' '}
                      و{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        Vulkan
                      </span>{' '}
                      لبطاقات{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        AMD / Intel
                      </span>
                      .
                    </>
                  ) : (
                    <>
                      Auto mode picks{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        CUDA
                      </span>{' '}
                      for{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        NVIDIA
                      </span>{' '}
                      GPUs and{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        Vulkan
                      </span>{' '}
                      for{' '}
                      <span className="ltr-isolated inline-block text-studio-primary">
                        AMD / Intel
                      </span>{' '}
                      GPUs.
                    </>
                  )}
                </p>
              </div>

              <button
                type="button"
                role="switch"
                aria-checked={preferCuda}
                aria-label={
                  isAr ? 'تفعيل تسريع CUDA' : 'Enable CUDA acceleration'
                }
                disabled={cudaToggleDisabled}
                onClick={() => onToggleCuda(!preferCuda)}
                className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-primary focus-visible:ring-offset-2 focus-visible:ring-offset-obsidian-card disabled:cursor-not-allowed disabled:opacity-50 ${
                  preferCuda
                    ? 'border-signal-emerald bg-signal-emerald/80'
                    : 'border-obsidian-subtle bg-obsidian-hover'
                }`}
              >
                <span
                  aria-hidden="true"
                  className={`inline-block h-4 w-4 rounded-full bg-white shadow-sm transition-transform duration-150 ${
                    isAr
                      ? preferCuda
                        ? '-translate-x-5'
                        : '-translate-x-1'
                      : preferCuda
                        ? 'translate-x-5'
                        : 'translate-x-1'
                  }`}
                />
              </button>
            </div>
          )}
        </div>
      ) : (
        <p className={`${isAr ? 'arabic-text ' : ''}mt-4 text-sm text-studio-secondary`}>
          {isAr
            ? 'لم يتم فحص مواصفات الجهاز بعد.'
            : 'Hardware has not been scanned yet.'}
        </p>
      )}
    </section>
  );
};
