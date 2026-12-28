import type { AppTheme } from '../store/settingsStore';

export interface ThemeMeta {
  id: AppTheme;
  labelAr: string;
  labelEn: string;
  descAr: string;
  descEn: string;
  canvasSwatch: string;
  surfaceSwatch: string;
  accentSwatch: string;
}

export const APP_THEMES: ThemeMeta[] = [
  {
    id: 'default',
    labelAr: 'الافتراضي (أوبسيديان)',
    labelEn: 'Default (Obsidian)',
    descAr: 'كحلي أوبسيديان عميق مع سيان كهربائي',
    descEn: 'Deep obsidian navy with electric cyan',
    canvasSwatch: '#0B1120',
    surfaceSwatch: '#131C31',
    accentSwatch: '#38BDF8',
  },
  {
    id: 'light',
    labelAr: 'فاتح',
    labelEn: 'Light',
    descAr: 'واجهة استوديو فاتحة عالية التباين',
    descEn: 'Crisp high-contrast bright studio',
    canvasSwatch: '#F8FAFC',
    surfaceSwatch: '#FFFFFF',
    accentSwatch: '#0891B2',
  },
  {
    id: 'dark',
    labelAr: 'داكن',
    labelEn: 'Dark',
    descAr: 'رمادي فحمي محايد للعمل الطويل',
    descEn: 'Neutral charcoal graphite studio',
    canvasSwatch: '#111215',
    surfaceSwatch: '#20232A',
    accentSwatch: '#38BDF8',
  },
  {
    id: 'oled',
    labelAr: 'OLED',
    labelEn: 'OLED',
    descAr: 'أسود نقي لشاشات الأوليد بحدود واضحة',
    descEn: 'Pitch-black canvas with crisp hairlines',
    canvasSwatch: '#000000',
    surfaceSwatch: '#0D0E12',
    accentSwatch: '#38BDF8',
  },
];
