import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import esbuild from 'esbuild';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const frontendRoot = path.resolve(__dirname, '..');

const tauriStubPlugin = {
  name: 'tauri-stub',
  setup(build) {
    build.onResolve({ filter: /^@tauri-apps\// }, (args) => ({
      path: args.path,
      namespace: 'tauri-stub',
    }));
    build.onLoad({ filter: /.*/, namespace: 'tauri-stub' }, () => ({
      contents:
        'export const invoke = async () => null; export const listen = async () => () => {}; export default {};',
      loader: 'js',
    }));
  },
};

let moduleSeq = 0;

async function loadTsModule(relPath) {
  const result = await esbuild.build({
    entryPoints: [path.join(frontendRoot, relPath)],
    bundle: true,
    platform: 'neutral',
    mainFields: ['module', 'main'],
    format: 'esm',
    write: false,
    define: {
      'import.meta.env': JSON.stringify({ MODE: 'test', DEV: false, PROD: true }),
    },
    plugins: [tauriStubPlugin],
  });
  const code = `${result.outputFiles[0].text}\n// instance-${++moduleSeq}`;
  const url = `data:text/javascript;base64,${Buffer.from(code, 'utf8').toString('base64')}`;
  return import(url);
}

function setupDomMock(initialEntries = []) {
  const store = new Map(initialEntries);
  const storage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
  };
  globalThis.localStorage = storage;
  globalThis.window = {
    localStorage: storage,
  };
  globalThis.document = {
    documentElement: {
      dataset: {},
      classList: { add: () => {}, remove: () => {}, toggle: () => {} },
      setAttribute: () => {},
      style: { setProperty: () => {} },
    },
  };
}

function extractPlaceholders(str) {
  return [...new Set(String(str).match(/\{[a-zA-Z0-9_]+\}/g) ?? [])].sort();
}

test('locales dictionary has 100% EN/AR key parity, non-empty strings, and identical placeholders', async () => {
  const { translations } = await loadTsModule('src/core/locales.ts');
  const en = translations.en;
  const ar = translations.ar;

  const enKeys = Object.keys(en);
  const arKeys = Object.keys(ar);

  const missingInAr = enKeys.filter((k) => !(k in ar));
  const extraInAr = arKeys.filter((k) => !(k in en));

  assert.deepEqual(missingInAr, [], `Keys missing in translations.ar: ${missingInAr.join(', ')}`);
  assert.deepEqual(extraInAr, [], `Extra keys in translations.ar: ${extraInAr.join(', ')}`);
  assert.equal(enKeys.length, arKeys.length);
  assert.ok(enKeys.length >= 1785, `Expected full dictionary, got ${enKeys.length} keys`);

  const emptyEn = enKeys.filter((k) => typeof en[k] !== 'string' || en[k].trim().length === 0);
  const emptyAr = arKeys.filter((k) => typeof ar[k] !== 'string' || ar[k].trim().length === 0);
  assert.deepEqual(emptyEn, [], `Empty strings in translations.en: ${emptyEn.join(', ')}`);
  assert.deepEqual(emptyAr, [], `Empty strings in translations.ar: ${emptyAr.join(', ')}`);

  const placeholderMismatches = [];
  for (const key of enKeys) {
    const enPh = extractPlaceholders(en[key]);
    const arPh = extractPlaceholders(ar[key]);
    if (enPh.join(',') !== arPh.join(',')) {
      placeholderMismatches.push(`${key}: en=[${enPh.join(',')}] vs ar=[${arPh.join(',')}]`);
    }
  }
  assert.deepEqual(
    placeholderMismatches,
    [],
    `Placeholder mismatches between EN and AR:\n${placeholderMismatches.join('\n')}`
  );
});

test('translations.ar contains zero occurrences of باتش and zero inline mixed Latin words', async () => {
  const { translations } = await loadTsModule('src/core/locales.ts');
  const ar = translations.ar;

  const batchLoanwordKeys = Object.entries(ar)
    .filter(([, val]) => val.includes('باتش'))
    .map(([k]) => k);
  assert.deepEqual(batchLoanwordKeys, [], `Forbidden word باتش found in keys: ${batchLoanwordKeys.join(', ')}`);

  const mixedLatinKeys = Object.entries(ar)
    .filter(([key, val]) => {
      if (key === 'switchLang') return false;
      const withoutPlaceholders = String(val).replace(/\{[a-zA-Z0-9_]+\}/g, '');
      return /[A-Za-z]/.test(withoutPlaceholders);
    })
    .map(([k, v]) => `${k}: ${v}`);
  assert.deepEqual(mixedLatinKeys, [], `Mixed Latin words found in Arabic strings:\n${mixedLatinKeys.join('\n')}`);
});

test('languages.ts normalizes canonical IDs, preserves dialects, detects RTL, and prevents self-translation', async () => {
  const {
    SUPPORTED_LANGUAGES,
    isAutoLanguage,
    resolveLanguage,
    canonicalLangId,
    isArabicLanguage,
    isRtlLanguage,
    getLanguageDirection,
    resolveNonSelfTargetLang,
    textMatchesTargetScript,
  } = await loadTsModule('src/core/languages.ts');

  assert.equal(SUPPORTED_LANGUAGES.length, 12);

  // Canonical ID normalization across short codes, ISO 639-2, English, and native names
  assert.equal(canonicalLangId('English'), 'en');
  assert.equal(canonicalLangId('eng'), 'en');
  assert.equal(canonicalLangId('Arabic'), 'ar');
  assert.equal(canonicalLangId('العربية'), 'ar');
  assert.equal(canonicalLangId('ja'), 'ja');
  assert.equal(canonicalLangId('jpn'), 'ja');
  assert.equal(canonicalLangId('日本語'), 'ja');
  assert.equal(canonicalLangId('Korean'), 'ko');
  assert.equal(canonicalLangId('한국어'), 'ko');
  assert.equal(canonicalLangId('zh-CN'), 'zh');
  assert.equal(canonicalLangId('中文'), 'zh');
  assert.equal(canonicalLangId('Español'), 'es');
  assert.equal(canonicalLangId('Français'), 'fr');
  assert.equal(canonicalLangId('Deutsch'), 'de');
  assert.equal(canonicalLangId('Italiano'), 'it');
  assert.equal(canonicalLangId('Português'), 'pt');
  assert.equal(canonicalLangId('Русский'), 'ru');
  assert.equal(canonicalLangId('Türkçe'), 'tr');

  // Auto-detect handling
  assert.equal(isAutoLanguage('auto'), true);
  assert.equal(isAutoLanguage('كشف تلقائي'), true);
  assert.equal(resolveLanguage('auto'), null);

  // Dialect preservation: Arabic dialect strings resolve canonical ID & RTL to 'ar'
  assert.equal(canonicalLangId('Arabic Egyptian'), 'ar');
  assert.equal(isArabicLanguage('Arabic Egyptian'), true);
  assert.equal(isRtlLanguage('Arabic Egyptian'), true);
  assert.equal(getLanguageDirection('العربية المصرية'), 'rtl');

  // RTL detection
  assert.equal(isRtlLanguage('ar'), true);
  assert.equal(isRtlLanguage('Hebrew'), true);
  assert.equal(isRtlLanguage('Persian'), true);
  assert.equal(isRtlLanguage('Urdu'), true);
  assert.equal(isRtlLanguage('ja'), false);
  assert.equal(isRtlLanguage('es'), false);
  assert.equal(getLanguageDirection('Japanese'), 'ltr');

  // Self-translation prevention
  assert.equal(resolveNonSelfTargetLang('Arabic', 'ar'), 'English');
  assert.equal(resolveNonSelfTargetLang('Arabic Egyptian', 'العربية'), 'English');
  assert.equal(resolveNonSelfTargetLang('Japanese', 'ja'), 'Arabic');
  assert.equal(resolveNonSelfTargetLang('English', 'en'), 'Arabic');
  assert.equal(resolveNonSelfTargetLang('auto', 'Arabic'), null);
  assert.equal(resolveNonSelfTargetLang('Japanese', 'Arabic'), null);

  // Target script matching
  assert.equal(textMatchesTargetScript('مرحبا بالعالم', 'Arabic'), true);
  assert.equal(textMatchesTargetScript('Hello world', 'Arabic'), false);
  assert.equal(textMatchesTargetScript('¡Hola mundo!', 'Spanish'), true);
  assert.equal(textMatchesTargetScript('こんにちは世界', 'ja'), true);
  assert.equal(textMatchesTargetScript('Привет мир', 'ru'), true);
});

test('translationStatus.ts does not skip Japanese or Chinese dialogue when skipSongs=true and sourceLang is ja/zh', async () => {
  const { isSkippedCue, computeTranslationBreakdown } = await loadTsModule(
    'src/core/translationStatus.ts'
  );

  const jaDialogueCue = {
    id: 1,
    start_ms: 1000,
    end_ms: 3000,
    text: '何をしているんだ？早く行こう！',
    translated_text: '',
    style: 'Default',
    speaker: '',
  };

  const zhDialogueCue = {
    id: 2,
    start_ms: 3500,
    end_ms: 5500,
    text: '你在做什么？我们快走吧！',
    translated_text: '',
    style: 'Default',
    speaker: '',
  };

  const jaKaraokeCue = {
    id: 3,
    start_ms: 6000,
    end_ms: 9000,
    text: '{\\k40}君の{\\k35}知らない{\\k50}物語',
    translated_text: '',
    style: 'Default',
    speaker: '',
  };

  // When sourceLang is ja / Japanese or zh / Chinese, dialogue cues must NOT be skipped
  assert.equal(isSkippedCue(jaDialogueCue, true, false, 'ja'), false);
  assert.equal(isSkippedCue(jaDialogueCue, true, false, 'Japanese'), false);
  assert.equal(isSkippedCue(zhDialogueCue, true, false, 'zh'), false);
  assert.equal(isSkippedCue(zhDialogueCue, true, false, 'Chinese'), false);

  // When sourceLang is English, raw Kana/Kanji lines are still treated as embedded song lyrics
  assert.equal(isSkippedCue(jaDialogueCue, true, false, 'English'), true);

  // Explicit karaoke ASS tags are still skipped even when sourceLang is ja
  assert.equal(isSkippedCue(jaKaraokeCue, true, false, 'ja'), true);

  const breakdown = computeTranslationBreakdown(
    [jaDialogueCue, jaKaraokeCue],
    [],
    true,
    false,
    'Arabic',
    'ja'
  );
  assert.equal(breakdown.total, 2);
  assert.equal(breakdown.skipped, 1);
  assert.equal(breakdown.untranslated, 1);
  assert.deepEqual(breakdown.untranslatedIds, [1]);
});

test('settingsStore.ts smart preset toggling, dialect preservation, and speaker_prepass hydration', async () => {
  setupDomMock();
  const { useSettingsStore } = await loadTsModule('src/store/settingsStore.ts');

  // Defaults remain off on initial creation
  const initial = useSettingsStore.getState().config;
  assert.equal(initial.speaker_prepass?.enabled, false);
  assert.equal(initial.second_pass_review?.enabled, false);

  // best_quality enables speaker_prepass and full second_pass_review (flagged_only = false)
  useSettingsStore.getState().setTranslationPreset('best_quality');
  let cfg = useSettingsStore.getState().config;
  assert.equal(cfg.translation_preset, 'best_quality');
  assert.equal(cfg.batch_size, 1);
  assert.equal(cfg.speaker_prepass?.enabled, true);
  assert.equal(cfg.second_pass_review?.enabled, true);
  assert.equal(cfg.second_pass_review?.flagged_only, false);

  // anime_context enables speaker_prepass and flagged_only second_pass_review
  useSettingsStore.getState().setTranslationPreset('anime_context');
  cfg = useSettingsStore.getState().config;
  assert.equal(cfg.translation_preset, 'anime_context');
  assert.equal(cfg.batch_size, 8);
  assert.equal(cfg.speaker_prepass?.enabled, true);
  assert.equal(cfg.second_pass_review?.enabled, true);
  assert.equal(cfg.second_pass_review?.flagged_only, true);

  // best_performance disables both pre-pass and second-pass review
  useSettingsStore.getState().setTranslationPreset('best_performance');
  cfg = useSettingsStore.getState().config;
  assert.equal(cfg.translation_preset, 'best_performance');
  assert.equal(cfg.batch_size, 15);
  assert.equal(cfg.speaker_prepass?.enabled, false);
  assert.equal(cfg.second_pass_review?.enabled, false);

  // Re-enable via anime_context, then verify balanced preserves prior toggles while best_performance disables them
  useSettingsStore.getState().setTranslationPreset('anime_context');
  assert.equal(useSettingsStore.getState().config.speaker_prepass?.enabled, true);
  assert.equal(useSettingsStore.getState().config.second_pass_review?.enabled, true);
  assert.equal(useSettingsStore.getState().config.second_pass_review?.flagged_only, true);
  useSettingsStore.getState().setTranslationPreset('balanced');
  cfg = useSettingsStore.getState().config;
  assert.equal(cfg.translation_preset, 'balanced');
  assert.equal(cfg.batch_size, 5);
  assert.equal(cfg.speaker_prepass?.enabled, true);
  assert.equal(cfg.second_pass_review?.enabled, true);
  assert.equal(cfg.second_pass_review?.flagged_only, true);

  useSettingsStore.getState().setTranslationPreset('best_performance');
  cfg = useSettingsStore.getState().config;
  assert.equal(cfg.speaker_prepass?.enabled, false);
  assert.equal(cfg.second_pass_review?.enabled, false);
  useSettingsStore.getState().setTranslationPreset('balanced');
  cfg = useSettingsStore.getState().config;
  assert.equal(cfg.speaker_prepass?.enabled, false);
  assert.equal(cfg.second_pass_review?.enabled, false);

  // Dialect preservation & self-translation prevention in language setters
  useSettingsStore.getState().setTargetLang('Arabic Egyptian');
  assert.equal(useSettingsStore.getState().config.target_lang, 'Arabic Egyptian');
  useSettingsStore.getState().setSourceLang('Arabic');
  assert.equal(useSettingsStore.getState().config.source_lang, 'Arabic');
  assert.equal(useSettingsStore.getState().config.target_lang, 'English');
});

test('legacy stored speaker_prepass with partial fields hydrates safely with defaults', async () => {
  setupDomMock([
    [
      'subnova_settings_v2',
      JSON.stringify({
        speaker_prepass: { enabled: true },
      }),
    ],
  ]);

  const { useSettingsStore } = await loadTsModule('src/store/settingsStore.ts');
  const prepass = useSettingsStore.getState().config.speaker_prepass;
  assert.equal(prepass?.enabled, true);
  assert.equal(prepass?.overwrite_existing, false);
  assert.equal(prepass?.confidence_threshold, 0.65);
  assert.equal(prepass?.pause_on_low_confidence, false);
  assert.equal(prepass?.chunk_size, null);
  assert.equal(prepass?.model_override, null);
});

test('speakerLabels.ts accepts partial heuristic metadata unless a Series Bible conflict exists', async () => {
  const { buildBibleGenderLookup, isCueNeedsReview } = await loadTsModule('src/core/speakerLabels.ts');
  const lookup = buildBibleGenderLookup([
    { name: 'Sakura', arabic_name: 'ساكورا', gender: 'female', aliases: [] },
  ]);

  const makeCue = (overrides) => ({
    id: 1,
    index: 1,
    start_ms: 0,
    end_ms: 1000,
    source_text: 'Hello',
    translated_text: '',
    ...overrides,
  });

  // 1st-person gender-only heuristic on SRT does not need manual review
  assert.equal(
    isCueNeedsReview(makeCue({ label_source: 'heuristic', speaker_gender: 'male' }), lookup),
    false
  );
  // Vocative addressee-only heuristic on SRT does not need manual review
  assert.equal(
    isCueNeedsReview(makeCue({ label_source: 'heuristic', addressee_gender: 'female' }), lookup),
    false
  );
  // ASS speaker-only heuristic does not need manual review
  assert.equal(
    isCueNeedsReview(makeCue({ label_source: 'heuristic', speaker: 'Narrator' }), lookup),
    false
  );
  // Empty heuristic with unknown gender still needs review
  assert.equal(
    isCueNeedsReview(makeCue({ label_source: 'heuristic', speaker_gender: 'unknown' }), lookup),
    true
  );
  // Bible gender conflict still flags heuristic cue for review
  assert.equal(
    isCueNeedsReview(
      makeCue({ label_source: 'heuristic', classified_speaker: 'Sakura', speaker_gender: 'male' }),
      lookup
    ),
    true
  );
});
