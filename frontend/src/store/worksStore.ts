import { create } from 'zustand';
import {
  MediaWorkType,
  WorkArchiveItem,
  WorkCharacter,
  WorkSummary,
  WorkTerm,
} from '../core/types';
import { api } from '../services/api';
import { useProjectStore } from './projectStore';

interface WorksState {
  works: WorkSummary[];
  activeWork: WorkArchiveItem | null;
  linkedWork: WorkArchiveItem | null;
  isLoading: boolean;
  isStudioOpen: boolean;
  isResearchOpen: boolean;
  researchInitialWorkId: string | null;

  openStudio: (workId?: string | null) => void;
  closeStudio: () => void;
  openResearch: (workId?: string | null) => void;
  closeResearch: () => void;

  fetchWorks: (q?: string, mediaType?: string) => Promise<void>;
  selectWork: (workId: string | null) => Promise<WorkArchiveItem | null>;
  syncLinkedWorkForProject: (workId?: string | null) => Promise<void>;

  createWork: (payload: {
    canonical_title: string;
    arabic_title?: string;
    media_type?: MediaWorkType;
    aliases?: string[];
    synopsis?: string;
    world_rules?: string;
  }) => Promise<WorkArchiveItem>;
  updateWork: (workId: string, payload: Partial<WorkArchiveItem>) => Promise<WorkArchiveItem>;
  deleteWork: (workId: string) => Promise<void>;

  saveCharacter: (workId: string, charData: Partial<WorkCharacter>, existingId?: string) => Promise<WorkCharacter>;
  deleteCharacter: (workId: string, charId: string) => Promise<void>;
  saveTerm: (
    workId: string,
    termData: Partial<WorkTerm> & { auto_forbidden?: boolean },
    existingId?: string
  ) => Promise<WorkTerm>;
  deleteTerm: (workId: string, termId: string) => Promise<void>;

  linkToProject: (workId: string, projectId: string) => Promise<void>;
  unlinkProject: (projectId: string) => Promise<void>;
}

export const useWorksStore = create<WorksState>((set, get) => ({
  works: [],
  activeWork: null,
  linkedWork: null,
  isLoading: false,
  isStudioOpen: false,
  isResearchOpen: false,
  researchInitialWorkId: null,

  openStudio: (workId) => {
    set({ isStudioOpen: true });
    get().fetchWorks().catch(() => {});
    if (workId) {
      get().selectWork(workId).catch(() => {});
    } else if (get().linkedWork) {
      set({ activeWork: get().linkedWork });
    }
  },
  closeStudio: () => set({ isStudioOpen: false }),

  openResearch: (workId = null) => set({ isResearchOpen: true, researchInitialWorkId: workId }),
  closeResearch: () => set({ isResearchOpen: false, researchInitialWorkId: null }),

  fetchWorks: async (q, mediaType) => {
    set({ isLoading: true });
    try {
      const res = await api.listWorks(q, mediaType);
      set({ works: res.works || [] });
    } finally {
      set({ isLoading: false });
    }
  },

  selectWork: async (workId) => {
    if (!workId) {
      set({ activeWork: null });
      return null;
    }
    const work = await api.getWork(workId);
    set((s) => ({
      activeWork: work,
      linkedWork: s.linkedWork?.id === work.id ? work : s.linkedWork,
    }));
    return work;
  },

  syncLinkedWorkForProject: async (workId) => {
    if (!workId) {
      set({ linkedWork: null });
      return;
    }
    try {
      const work = await api.getWork(workId);
      set({ linkedWork: work });
    } catch {
      set({ linkedWork: null });
    }
  },

  createWork: async (payload) => {
    const created = await api.createWork(payload);
    await get().fetchWorks();
    set({ activeWork: created });
    return created;
  },

  updateWork: async (workId, payload) => {
    const updated = await api.updateWork(workId, payload);
    await get().fetchWorks();
    set((s) => ({
      activeWork: s.activeWork?.id === workId ? updated : s.activeWork,
      linkedWork: s.linkedWork?.id === workId ? updated : s.linkedWork,
    }));
    return updated;
  },

  deleteWork: async (workId) => {
    await api.deleteWork(workId);
    const curProj = useProjectStore.getState().currentProject;
    if (curProj && curProj.work_id === workId) {
      useProjectStore.setState({ currentProject: { ...curProj, work_id: null } });
    }
    await get().fetchWorks();
    set((s) => ({
      activeWork: s.activeWork?.id === workId ? null : s.activeWork,
      linkedWork: s.linkedWork?.id === workId ? null : s.linkedWork,
    }));
  },

  saveCharacter: async (workId, charData, existingId) => {
    const saved = existingId
      ? await api.updateWorkCharacter(workId, existingId, charData)
      : await api.addWorkCharacter(workId, charData);
    await get().selectWork(workId);
    await get().fetchWorks();
    return saved;
  },

  deleteCharacter: async (workId, charId) => {
    await api.deleteWorkCharacter(workId, charId);
    await get().selectWork(workId);
    await get().fetchWorks();
  },

  saveTerm: async (workId, termData, existingId) => {
    const saved = existingId
      ? await api.updateWorkTerm(workId, existingId, termData)
      : await api.addWorkTerm(workId, termData);
    await get().selectWork(workId);
    await get().fetchWorks();
    return saved;
  },

  deleteTerm: async (workId, termId) => {
    await api.deleteWorkTerm(workId, termId);
    await get().selectWork(workId);
    await get().fetchWorks();
  },

  linkToProject: async (workId, projectId) => {
    const res = await api.linkProjectToWork(workId, projectId);
    const curProj = useProjectStore.getState().currentProject;
    if (curProj && curProj.id === projectId) {
      useProjectStore.setState({ currentProject: { ...curProj, work_id: workId } });
    }
    set({ linkedWork: res.work, activeWork: res.work });
  },

  unlinkProject: async (projectId) => {
    await api.unlinkProjectFromWork(projectId);
    const curProj = useProjectStore.getState().currentProject;
    if (curProj && curProj.id === projectId) {
      useProjectStore.setState({ currentProject: { ...curProj, work_id: null } });
    }
    set({ linkedWork: null });
  },
}));
