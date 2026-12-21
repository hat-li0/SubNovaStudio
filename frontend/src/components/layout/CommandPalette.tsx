import React, { useState, useEffect, useRef } from 'react';
import { useProjectStore } from '../../store/projectStore';
import { usePlayerStore } from '../../store/playerStore';
import { useHistoryStore } from '../../store/historyStore';
import {
  Search,
  Play,
  Scissors,
  Merge,
  Trash2,
  Download,
  Plus,
  Undo2,
  Redo2,
  Layers,
  BookMarked,
} from 'lucide-react';
import { useBatchStore } from '../../store/batchStore';
import { useWorksStore } from '../../store/worksStore';
import { useI18nStore } from '../../store/i18nStore';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  onOpenExportModal: () => void;
}

export const CommandPalette: React.FC<Props> = ({ isOpen, onClose, onOpenExportModal }) => {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const {
    cues,
    activeCueId,
    addCue,
    deleteSelectedCues,
    mergeAdjacentCues,
    splitCueAtTime,
  } = useProjectStore();

  const { isPlaying, setIsPlaying, currentTimeMs } = usePlayerStore();
  const { undo, redo } = useHistoryStore();
  const t = useI18nStore((s) => s.t);

  const commands = [
    {
      id: 'play_pause',
      title: isPlaying ? 'Pause Video Playback' : 'Play Video Playback',
      shortcut: 'Space',
      icon: Play,
      action: () => setIsPlaying(!isPlaying),
    },
    {
      id: 'add_cue',
      title: 'Add New Subtitle Cue',
      shortcut: 'Ctrl+N',
      icon: Plus,
      action: () => addCue(activeCueId || undefined),
    },
    {
      id: 'split_cue',
      title: 'Split Active Cue at Playhead Time',
      shortcut: 'Ctrl+\\',
      icon: Scissors,
      action: () => {
        if (activeCueId) splitCueAtTime(activeCueId, currentTimeMs);
      },
    },
    {
      id: 'merge_cues',
      title: 'Merge Selected Adjacent Cues',
      shortcut: 'Ctrl+M',
      icon: Merge,
      action: () => mergeAdjacentCues(),
    },
    {
      id: 'delete_cues',
      title: 'Delete Selected Subtitle Cues',
      shortcut: 'Del',
      icon: Trash2,
      action: () => deleteSelectedCues(),
    },
    {
      id: 'export',
      title: 'Export Subtitles or Video Mux',
      shortcut: 'Ctrl+E',
      icon: Download,
      action: () => onOpenExportModal(),
    },
    {
      id: 'batch_translate',
      title: t('cmdBatchFolderTitle'),
      shortcut: 'Ctrl+Shift+B',
      icon: Layers,
      action: () => {
        onClose();
        useBatchStore.getState().openModal();
      },
    },
    {
      id: 'works_archive',
      title: t('cmdWorksArchiveTitle'),
      shortcut: 'Studio',
      icon: BookMarked,
      action: () => {
        onClose();
        useWorksStore.getState().openStudio();
      },
    },
    {
      id: 'undo',
      title: 'Undo Last Action',
      shortcut: 'Ctrl+Z',
      icon: Undo2,
      action: () => {
        const prev = undo(cues);
        if (prev) {
          useProjectStore.getState().setCues(prev, false);
          useProjectStore.getState().saveCurrentProject().catch(() => {});
        }
      },
    },
    {
      id: 'redo',
      title: 'Redo Action',
      shortcut: 'Ctrl+Y',
      icon: Redo2,
      action: () => {
        const next = redo(cues);
        if (next) {
          useProjectStore.getState().setCues(next, false);
          useProjectStore.getState().saveCurrentProject().catch(() => {});
        }
      },
    },
  ];

  const filtered = commands.filter((c) =>
    c.title.toLowerCase().includes(query.toLowerCase())
  );

  useEffect(() => {
    if (isOpen) {
      setQuery('');
      setSelectedIndex(0);
      setTimeout(() => inputRef.current?.focus(), 50);
    }
  }, [isOpen]);

  // Close on Escape key
  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  const handleSelect = (index: number) => {
    const cmd = filtered[index];
    if (cmd) {
      cmd.action();
      onClose();
    }
  };

  const handleInputKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filtered.length > 0) {
        setSelectedIndex((prev) => (prev + 1) % filtered.length);
      }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filtered.length > 0) {
        setSelectedIndex((prev) => (prev - 1 + filtered.length) % filtered.length);
      }
    } else if (e.key === 'Enter') {
      e.preventDefault();
      handleSelect(selectedIndex);
    }
  };

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-start justify-center pt-24 p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-lg shadow-2xl overflow-hidden flex flex-col"
      >
        {/* Input bar */}
        <div className="flex items-center gap-3 px-4 py-3 border-b border-obsidian-border">
          <Search className="w-4 h-4 text-slate-400" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            onKeyDown={handleInputKeyDown}
            placeholder="Type a command or action..."
            className="flex-1 bg-transparent text-sm text-slate-100 placeholder-slate-500 outline-none"
          />
          <kbd className="px-1.5 py-0.5 rounded bg-obsidian-hover border border-obsidian-border text-[10px] font-mono text-slate-400">
            ESC
          </kbd>
        </div>

        {/* Results List */}
        <div className="max-h-80 overflow-y-auto p-2 flex flex-col gap-1">
          {filtered.length === 0 ? (
            <div className="text-center py-6 text-slate-500 text-xs">No matching commands</div>
          ) : (
            filtered.map((cmd, idx) => {
              const Icon = cmd.icon;
              const isSelected = idx === selectedIndex;
              return (
                <div
                  key={cmd.id}
                  onClick={() => handleSelect(idx)}
                  onMouseEnter={() => setSelectedIndex(idx)}
                  className={`flex items-center justify-between px-3 py-2 rounded-lg cursor-pointer text-xs transition-colors ${
                    isSelected
                      ? 'bg-indigo-600 text-white shadow-sm'
                      : 'text-slate-300 hover:bg-obsidian-hover'
                  }`}
                >
                  <div className="flex items-center gap-2.5">
                    <Icon className="w-4 h-4 shrink-0" />
                    <span>{cmd.title}</span>
                  </div>
                  {cmd.shortcut && (
                    <kbd
                      className={`px-1.5 py-0.5 rounded text-[10px] font-mono ${
                        isSelected ? 'bg-indigo-700 text-white' : 'bg-obsidian-hover text-slate-400'
                      }`}
                    >
                      {cmd.shortcut}
                    </kbd>
                  )}
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
};
