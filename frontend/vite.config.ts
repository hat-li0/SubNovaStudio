import { defineConfig, loadEnv } from 'vite';
import react from '@vitejs/plugin-react';
import path from 'path';

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '');
  const backendPort = env.VITE_BACKEND_PORT || process.env.VITE_BACKEND_PORT || '8000';

  return {
    base: './',
    plugins: [react()],
    resolve: {
      alias: {
        '@': path.resolve(__dirname, './src'),
      },
    },
    optimizeDeps: {
      exclude: ['jassub'],
    },
    worker: {
      format: 'es',
    },
    build: {
      rollupOptions: {
        output: {
          manualChunks(id) {
            const p = id.replace(/\\/g, '/');
            if (
              p.includes('/node_modules/react/') ||
              p.includes('/node_modules/react-dom/') ||
              p.includes('/node_modules/scheduler/')
            ) {
              return 'vendor-react';
            }
            if (p.includes('/node_modules/wavesurfer.js/')) {
              return 'vendor-wavesurfer';
            }
            if (p.includes('/node_modules/lucide-react/')) {
              return 'vendor-icons';
            }
            if (
              p.includes('/node_modules/@tanstack/') ||
              p.includes('/node_modules/zustand/') ||
              p.includes('/node_modules/clsx/') ||
              p.includes('/node_modules/tailwind-merge/')
            ) {
              return 'vendor-ui';
            }
            if (p.includes('/src/components/modals/')) {
              return 'studio-modals';
            }
          },
        },
      },
    },
    server: {
      port: 5173,
      cors: {
        origin: ['http://localhost:5173', 'http://127.0.0.1:5173'],
        credentials: true,
      },
      allowedHosts: ['localhost', '127.0.0.1'],
      proxy: {
        '/api': {
          target: `http://127.0.0.1:${backendPort}`,
          changeOrigin: true,
        },
        '/media': {
          target: `http://127.0.0.1:${backendPort}`,
          changeOrigin: true,
        },
        '/ws': {
          target: `ws://127.0.0.1:${backendPort}`,
          ws: true,
        },
      },
    },
  };
});
