import React, { useEffect, useState } from 'react';
import { MediaTrack } from '../../core/types';
import { useProjectStore } from '../../store/projectStore';
import { useI18nStore } from '../../store/i18nStore';
import { runTrackExtractionTask } from '../../services/mediaTasks';
import { Layers, Film, Check, Loader2, Music, X, AlertCircle } from 'lucide-react';

interface Props {
  isOpen: boolean;
  onClose: () => void;
  mediaPath: string;
  tracks: MediaTrack[];
}

const isBitmapCodec = (codec: string) => {
  const c = (codec || '').toLowerCase();
  return c.includes('pgs') || c.includes('dvd') || c.includes('vobsub') || c.includes('xsub') || c.includes('dvb');
};

export const TrackExtractorModal: React.FC<Props> = ({ isOpen, onClose, mediaPath, tracks }) => {
  const { currentProject } = useProjectStore();
  const t = useI18nStore((s) => s.t);
  const locale = useI18nStore((s) => s.locale);

  const [selectedTrackIndex, setSelectedTrackIndex] = useState<number | null>(null);
  const [isExtracting] = useState(false);
  const [extractAudio, setExtractAudio] = useState(true);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    const subTracks = tracks.filter((t) => t.track_type === 'subtitle');
    const textTracks = subTracks.filter((t) => !(t.is_bitmap || isBitmapCodec(t.codec_name)));
    const best =
      textTracks.find((t) => (t.language || '').toLowerCase().startsWith('en')) ||
      textTracks.find((t) => t.is_default) ||
      textTracks[0] ||
      null;
    setSelectedTrackIndex(best ? best.index : null);
  }, [isOpen, tracks]);

  useEffect(() => {
    if (!isOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isExtracting) {
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isOpen, isExtracting, onClose]);

  if (!isOpen) return null;

  const subtitleTracks = tracks.filter((t) => t.track_type === 'subtitle');

  const handleExtract = async () => {
    if (selectedTrackIndex === null || !currentProject) return;
    const selectedTrack = subtitleTracks.find((t) => t.index === selectedTrackIndex);
    if (selectedTrack && (selectedTrack.is_bitmap || isBitmapCodec(selectedTrack.codec_name))) {
      setErrorMessage(
        locale === 'ar'
          ? 'مسارات الترجمة المصوّرة (PGS/VobSub) لا يمكن استخراجها كنص. يرجى اختيار مسار نصي.'
          : 'Bitmap subtitle streams (PGS/VobSub) cannot be extracted as text. Please select a text track.'
      );
      return;
    }

    const targetProjectId = currentProject.id;
    onClose();
    runTrackExtractionTask({
      projectId: targetProjectId,
      mediaPath,
      streamIndex: selectedTrackIndex,
      codecName: selectedTrack?.codec_name || 'subrip',
      extractAudio,
    }).catch(() => {});
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/80 flex items-center justify-center p-4">
      <div className="bg-obsidian-card border border-obsidian-border rounded-xl w-full max-w-xl shadow-lg overflow-hidden flex flex-col">
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-obsidian-border bg-obsidian-hover/50">
          <div className="flex items-center gap-2 text-studio-primary font-semibold">
            <Layers className="w-5 h-5 text-indigo-400" />
            <span>{t('trackInspectorTitle')}</span>
          </div>
          <button onClick={onClose} className="p-1 rounded-md text-studio-secondary hover:text-studio-primary hover:bg-studio-elevated">
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Error message */}
        {errorMessage && (
          <div className="mx-5 mt-3 p-2.5 rounded bg-rose-950/70 border border-rose-800/50 text-rose-300 text-xs flex items-center justify-between">
            <div className="flex items-center gap-1.5">
              <AlertCircle className="w-3.5 h-3.5 shrink-0" />
              <span>{errorMessage}</span>
            </div>
            <button onClick={() => setErrorMessage(null)} className="text-rose-400 hover:text-rose-100">✕</button>
          </div>
        )}

        {/* Content */}
        <div className="p-5 flex flex-col gap-4">
          <div className="flex items-center gap-2 text-xs text-studio-secondary">
            <Film className="w-4 h-4 text-studio-muted" />
            <span className="font-mono truncate">{mediaPath}</span>
          </div>

          <p className="text-xs text-studio-secondary">
            {locale === 'ar'
              ? 'اختر مسار ترجمة مدمجاً اكتشفه ffprobe لاستيراده مباشرة إلى SubNova AST خلال أجزاء من الثانية.'
              : 'Select an embedded subtitle stream detected by ffprobe to import directly into SubNova AST in milliseconds.'}
          </p>

          {/* Subtitle Tracks List */}
          <div className="flex flex-col gap-2 max-h-60 overflow-y-auto">
            {subtitleTracks.length === 0 ? (
              <div className="text-center py-6 text-studio-muted text-xs">
                {locale === 'ar'
                  ? 'لم يتم العثور على مسارات ترجمة نصية مدمجة داخل هذا الملف.'
                  : 'No embedded text subtitle tracks found in this container.'}
              </div>
            ) : (
              subtitleTracks.map((track) => {
                const isBitmap = track.is_bitmap || isBitmapCodec(track.codec_name);
                const isSelected = selectedTrackIndex === track.index;
                return (
                  <div
                    key={track.index}
                    onClick={() => {
                      if (!isBitmap) {
                        setSelectedTrackIndex(track.index);
                      }
                    }}
                    className={`flex items-center justify-between p-3 rounded-lg border transition-all ${
                      isBitmap
                        ? 'bg-obsidian-canvas/60 border-obsidian-border opacity-50 cursor-not-allowed text-studio-muted'
                        : isSelected
                        ? 'bg-accent-indigo/15 border-accent-indigo text-studio-primary cursor-pointer'
                        : 'bg-obsidian-canvas border-obsidian-border text-studio-secondary hover:border-studio-border cursor-pointer'
                    }`}
                  >
                    <div className="flex items-center gap-3">
                      <div
                        className={`w-4 h-4 rounded-full border flex items-center justify-center ${
                          isBitmap
                            ? 'border-studio-border bg-studio-elevated'
                            : isSelected
                            ? 'border-indigo-400 bg-indigo-500'
                            : 'border-studio-border-strong'
                        }`}
                      >
                        {isSelected && !isBitmap && <Check className="w-2.5 h-2.5 text-white" />}
                      </div>
                      <div className="flex flex-col">
                        <div className="flex items-center gap-2">
                          <span className="font-semibold text-xs text-studio-primary">
                            {locale === 'ar'
                              ? `المسار #${track.index}: ${track.title || 'مسار ترجمة'}`
                              : `Track #${track.index}: ${track.title || 'Subtitle Stream'}`}
                          </span>
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-obsidian-hover text-indigo-300 font-mono uppercase">
                            {track.language || 'und'}
                          </span>
                          {isBitmap && (
                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-rose-950/80 text-rose-300 border border-rose-800/40 font-mono">
                              {locale === 'ar'
                                ? '[مصوّر: يتطلب OCR - غير مدعوم]'
                                : '[Bitmap: Requires OCR - Not Supported]'}
                            </span>
                          )}
                        </div>
                        <span className="text-[11px] text-studio-muted font-mono">
                          {locale === 'ar' ? 'الترميز:' : 'Codec:'} {track.codec_name}{' '}
                          {track.is_default && (locale === 'ar' ? '• افتراضي' : '• Default')}{' '}
                          {track.is_forced && (locale === 'ar' ? '• إجباري' : '• Forced')}
                        </span>
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>

          {/* Waveform Checkbox */}
          <label className="flex items-center gap-2 text-xs text-studio-secondary cursor-pointer select-none">
            <input
              type="checkbox"
              checked={extractAudio}
              onChange={(e) => setExtractAudio(e.target.checked)}
              className="rounded border-obsidian-border bg-obsidian-hover text-indigo-500 focus:ring-0"
            />
            <Music className="w-3.5 h-3.5 text-indigo-400" />
            <span>
              {locale === 'ar'
                ? 'استخراج المسار الصوتي أيضاً لعرض الموجة الصوتية التفاعلية عبر WaveSurfer'
                : 'Also extract audio stream for interactive WaveSurfer waveform timeline'}
            </span>
          </label>
        </div>

        {/* Footer */}
        <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-obsidian-border bg-obsidian-hover/30">
          <button
            onClick={onClose}
            className="px-3 py-1.5 rounded-md hover:bg-studio-elevated text-studio-secondary hover:text-studio-primary text-xs transition-colors"
          >
            {t('confirmCancel')}
          </button>
          <button
            onClick={handleExtract}
            disabled={selectedTrackIndex === null || isExtracting}
            className="px-4 py-1.5 rounded-md bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white font-medium flex items-center gap-1.5 text-xs transition-colors shadow-sm"
          >
            {isExtracting ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Check className="w-3.5 h-3.5" />}
            <span>
              {isExtracting
                ? locale === 'ar'
                  ? 'جارٍ الاستخراج عبر FFmpeg...'
                  : 'Extracting via FFmpeg...'
                : locale === 'ar'
                ? 'استخراج المسار إلى المشروع'
                : 'Extract Track into Project'}
            </span>
          </button>
        </div>
      </div>
    </div>
  );
};
