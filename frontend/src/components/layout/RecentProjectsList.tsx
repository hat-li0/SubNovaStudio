import React from 'react';
import { FileText, Trash2 } from 'lucide-react';
import { getLanguageLabel } from '../../core/languages';
import { useToastStore } from '../../store/toastStore';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  projects: any[];
  currentProjectId?: string;
  isLoading: boolean;
  onSelectProject: (id: string) => void;
  onDeleteProject: (id: string, e: React.MouseEvent) => void;
}

export const RecentProjectsList: React.FC<Props> = ({
  projects,
  currentProjectId,
  isLoading,
  onSelectProject,
  onDeleteProject,
}) => {
  const requestConfirm = useToastStore((s) => s.requestConfirm);
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);

  return (
    <div className="flex flex-col gap-2">
      <span className="text-xs font-semibold text-studio-secondary">
        {t('recentProjectsCount', { count: projects.length })}
      </span>

      {isLoading ? (
        <div className="flex flex-col gap-2 py-2" role="status" aria-busy="true">
          {[1, 2, 3].map((n) => (
            <div key={n} className="h-14 rounded-lg bg-obsidian-hover/60 animate-pulse border border-obsidian-border" />
          ))}
        </div>
      ) : projects.length === 0 ? (
        <div className="text-center py-8 text-studio-muted text-xs">{t('recentProjectsEmpty')}</div>
      ) : (
        <div className="flex flex-col gap-1.5 max-h-56 overflow-y-auto">
          {projects.map((proj) => {
            const isCurrent = currentProjectId === proj.id;
            return (
              <div
                key={proj.id}
                onClick={() => onSelectProject(proj.id)}
                className={`flex items-center justify-between p-3 rounded-lg border cursor-pointer transition-all ${
                  isCurrent
                    ? 'bg-brand-primary/10 border-brand-primary/60 text-studio-primary'
                    : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:border-obsidian-subtle'
                }`}
              >
                <div className="flex items-center gap-3 min-w-0">
                  <FileText className="w-4 h-4 text-brand-primary shrink-0" />
                  <div className="flex flex-col min-w-0">
                    <span className="font-semibold text-xs text-studio-primary truncate">{proj.name}</span>
                    <span className="text-[10px] text-studio-muted font-mono tabular-nums">
                      {t('recentProjectMetaSummary', {
                        cues: proj.cue_count || 0,
                        translated: proj.translated_count || 0,
                        lang: getLanguageLabel(proj.target_lang || 'Arabic', locale),
                      })}
                    </span>
                  </div>
                </div>

                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    requestConfirm({
                      title: t('confirmDeleteTitle'),
                      message: t('recentProjectsDeleteConfirm', { name: proj.name }),
                      destructive: true,
                      onConfirm: () => onDeleteProject(proj.id, e),
                    });
                  }}
                  aria-label={t('recentProjectsDeleteAria', { name: proj.name })}
                  className="p-1.5 rounded text-studio-muted hover:text-rose-400 hover:bg-rose-950/40 transition-colors"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
