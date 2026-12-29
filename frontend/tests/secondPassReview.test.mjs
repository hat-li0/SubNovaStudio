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

test('second-pass review defaults off with flagged_only off and toggles cleanly', async () => {
  setupDomMock();

  const { useSettingsStore } = await loadTsModule('src/store/settingsStore.ts');
  const initial = useSettingsStore.getState().config.second_pass_review;
  assert.equal(initial?.enabled, false);
  assert.equal(initial?.flagged_only, false);
  assert.equal(initial?.chunk_size, 25);

  useSettingsStore.getState().setSecondPassReview({ enabled: true, flagged_only: true, chunk_size: 28 });
  const updated = useSettingsStore.getState().config.second_pass_review;
  assert.equal(updated?.enabled, true);
  assert.equal(updated?.flagged_only, true);
  assert.equal(updated?.chunk_size, 28);

  useSettingsStore.getState().setSecondPassReview({ flagged_only: false, chunk_size: 99 });
  const clamped = useSettingsStore.getState().config.second_pass_review;
  assert.equal(clamped?.enabled, true);
  assert.equal(clamped?.flagged_only, false);
  assert.equal(clamped?.chunk_size, 30);
});

test('legacy stored second_pass_review without flagged_only hydrates safely', async () => {
  setupDomMock([
    [
      'subnova_settings_v2',
      JSON.stringify({
        second_pass_review: { enabled: true, chunk_size: 22, model_override: null },
      }),
    ],
  ]);

  const { useSettingsStore } = await loadTsModule('src/store/settingsStore.ts');
  const hydrated = useSettingsStore.getState().config.second_pass_review;
  assert.equal(hydrated?.enabled, true);
  assert.equal(hydrated?.flagged_only, false);
  assert.equal(hydrated?.chunk_size, 22);
});

test('locales define reviewPassFlaggedOnly in English and Arabic', async () => {
  const { translations } = await loadTsModule('src/core/locales.ts');
  assert.equal(translations.en.reviewPassFlaggedOnly, 'Review flagged cues only');
  assert.ok(
    typeof translations.ar.reviewPassFlaggedOnly === 'string' &&
      translations.ar.reviewPassFlaggedOnly.length > 0
  );
});
