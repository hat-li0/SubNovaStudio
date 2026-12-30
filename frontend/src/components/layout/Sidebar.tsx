import React from 'react';
import { Cpu, BookOpen, BookMarked, ShieldCheck, Sliders, ChevronLeft, ChevronRight } from 'lucide-react';
import { useI18nStore } from '../../store/i18nStore';
import { useWorksStore } from '../../store/worksStore';

export type ActiveTab = 'ai_engine' | 'works_archive' | 'glossary' | 'qa_linter' | 'sync_tools';

interface Props {
  activeTab: ActiveTab;
  setActiveTab: (tab: ActiveTab) => void;
  isCollapsed: boolean;
  setIsCollapsed: (collapsed: boolean) => void;
  qaCount: number;
}

export const Sidebar: React.FC<Props> = ({
  activeTab,
  setActiveTab,
  isCollapsed,
  setIsCollapsed,
  qaCount,
}) => {
  const t = useI18nStore((s) => s.t);
  const dir = useI18nStore((s) => s.dir);
  const linkedWork = useWorksStore((s) => s.linkedWork);

  const tabs = [
    { id: 'ai_engine' as ActiveTab, label: t('tabAiEngine'), icon: Cpu },
    {
      id: 'works_archive' as ActiveTab,
      label: t('tabWorksArchive'),
      icon: BookMarked,
      dot: Boolean(linkedWork),
    },
    { id: 'glossary' as ActiveTab, label: t('tabGlossary'), icon: BookOpen },
    {
      id: 'qa_linter' as ActiveTab,
      label: t('tabQaLinter'),
      icon: ShieldCheck,
      badge: qaCount > 0 ? qaCount : undefined,
    },
    { id: 'sync_tools' as ActiveTab, label: t('tabSyncTools'), icon: Sliders },
  ];

  const ExpandIcon = dir === 'rtl' ? ChevronLeft : ChevronRight;
  const CollapseIcon = dir === 'rtl' ? ChevronRight : ChevronLeft;

  return (
    <nav aria-label={t('shellStudioToolsAria')} className="hidden sm:flex bg-studio-surface border-e border-studio-border-subtle select-none h-full shrink-0">
      <div className="w-14 flex flex-col items-center py-3 gap-2.5">
        {tabs.map((tab) => {
          const Icon = tab.icon;
          const isActive = activeTab === tab.id && !isCollapsed;
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => {
                if (activeTab === tab.id && !isCollapsed) {
                  setIsCollapsed(true);
                } else {
                  setActiveTab(tab.id);
                  setIsCollapsed(false);
                }
              }}
              aria-label={tab.label}
              aria-pressed={isActive}
              title={tab.label}
              className={`relative w-10 h-10 rounded-control border flex items-center justify-center transition-colors ${
                isActive
                  ? 'bg-accent-soft text-accent-primary border-accent-primary/35'
                  : 'border-transparent text-studio-secondary hover:text-studio-primary hover:bg-studio-hover'
              }`}
            >
              <Icon className="w-5 h-5" />
              {'dot' in tab && tab.dot && (
                <span className="absolute top-1 end-1 w-2 h-2 rounded-full bg-status-success" />
              )}
              {'badge' in tab && tab.badge && (
                <span
                  dir="ltr"
                  className="absolute -top-1 -end-1 px-1.5 py-0.5 rounded-badge text-[11px] leading-none font-mono font-semibold bg-status-danger text-white tabular-nums ltr-isolated"
                >
                  {tab.badge}
                </span>
              )}
            </button>
          );
        })}

        <button
          type="button"
          onClick={() => setIsCollapsed(!isCollapsed)}
          aria-label={isCollapsed ? t('expandPanel') : t('collapsePanel')}
          title={isCollapsed ? t('expandPanel') : t('collapsePanel')}
          className="mt-auto w-8 h-8 rounded-control flex items-center justify-center text-studio-muted hover:text-studio-primary hover:bg-studio-hover transition-colors"
        >
          {isCollapsed ? <ExpandIcon className="w-4 h-4" /> : <CollapseIcon className="w-4 h-4" />}
        </button>
      </div>
    </nav>
  );
};
