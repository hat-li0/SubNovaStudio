import { SubtitleCue, GlossaryEntry } from './types';

export const RAW_DEMO_CUES: SubtitleCue[] = [
  {
    id: 1,
    start_ms: 1000,
    end_ms: 6000,
    text: "Good morning, Night City! Yesterday's body count rounded out to a solid and sturdy thirty!",
    translated_text: "صباح الخير يا مدينة الليل! حصيلة جثث الأمس استقرت عند ثلاثين جثة كاملة وراسخة!",
    speaker: 'Radio Host',
    style: 'Default',
  },
  {
    id: 2,
    start_ms: 6500,
    end_ms: 9500,
    text: "Ten down in Heywood, thanks to uninterrupted gang wars.",
    translated_text: "عشرة سقطوا في هايوود، بفضل حروب العصابات المستعرة دون توقف.",
    speaker: 'Radio Host',
    style: 'Default',
  },
  {
    id: 3,
    start_ms: 10000,
    end_ms: 14500,
    text: "Don't let them catch you slipping. Keep your chrome polished and your iron loaded.",
    translated_text: "إياك أن تدعهم يباغتونك وأنت غافل. حافظ على بريق عتادك وأبقِ سلاحك مذخراً.",
    speaker: 'Radio Host',
    style: 'Default',
  },
  {
    id: 4,
    start_ms: 15000,
    end_ms: 18500,
    text: "Hey V, we got a big gig at the Afterlife tonight. Are you in?",
    translated_text: "مرحباً يا في، لدينا مهمة كبرى في حانة الآفترلايف الليلة. هل ستنضم إلينا؟",
    speaker: 'Jackie',
    style: 'Default',
  },
  {
    id: 5,
    start_ms: 19000,
    end_ms: 22500,
    text: "Depends on the fixer. If it's Dex, count me out.",
    translated_text: "يعتمد ذلك على الوسيط. إن كان ديكس، فلا تحسبني معكم.",
    speaker: 'V',
    style: 'Default',
  },
];

export const RAW_DEMO_GLOSSARY: GlossaryEntry[] = [
  { term: 'Night City', target: 'مدينة الليل', notes: 'اسم المدينة الخيالية' },
  { term: 'Afterlife', target: 'حانة الآفترلايف', notes: 'اسم الحانة الشهيرة' },
  { term: 'Fixer', target: 'وسيط صفقات', notes: 'مصطلح في عالم السايبربانك' },
];

export function getDemoCues(): SubtitleCue[] {
  return RAW_DEMO_CUES.map((c) => ({ ...c }));
}

export function getDemoGlossary(): GlossaryEntry[] {
  return RAW_DEMO_GLOSSARY.map((g) => ({ ...g }));
}

export const DEMO_CUES: SubtitleCue[] = getDemoCues();
export const DEMO_GLOSSARY: GlossaryEntry[] = getDemoGlossary();
