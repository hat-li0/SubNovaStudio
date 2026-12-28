/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        studio: {
          canvas: 'rgb(var(--bg-canvas-rgb) / <alpha-value>)',
          surface: 'rgb(var(--bg-surface-rgb) / <alpha-value>)',
          elevated: 'rgb(var(--bg-elevated-rgb) / <alpha-value>)',
          hover: 'rgb(var(--bg-hover-rgb) / <alpha-value>)',
          'border-subtle': 'rgb(var(--border-subtle-rgb) / <alpha-value>)',
          border: 'rgb(var(--border-default-rgb) / <alpha-value>)',
          'border-strong': 'rgb(var(--border-strong-rgb) / <alpha-value>)',
          primary: 'rgb(var(--text-primary-rgb) / <alpha-value>)',
          secondary: 'rgb(var(--text-secondary-rgb) / <alpha-value>)',
          muted: 'rgb(var(--text-muted-rgb) / <alpha-value>)',
        },
        accent: {
          primary: 'rgb(var(--accent-primary-rgb) / <alpha-value>)',
          hover: 'rgb(var(--accent-hover-rgb) / <alpha-value>)',
          soft: 'var(--accent-soft)',
          indigo: 'rgb(var(--accent-indigo-rgb) / <alpha-value>)',
          'indigo-soft': 'var(--accent-indigo-soft)',
          ink: 'var(--accent-ink)',
        },
        status: {
          success: 'rgb(var(--status-success-rgb) / <alpha-value>)',
          warning: 'rgb(var(--status-warning-rgb) / <alpha-value>)',
          danger: 'rgb(var(--status-danger-rgb) / <alpha-value>)',
        },
        // Backward-compatible aliases mapped to DESIGN.md CSS variables
        obsidian: {
          canvas: 'rgb(var(--bg-canvas-rgb) / <alpha-value>)',
          card: 'rgb(var(--bg-surface-rgb) / <alpha-value>)',
          elevated: 'rgb(var(--bg-elevated-rgb) / <alpha-value>)',
          hover: 'rgb(var(--bg-hover-rgb) / <alpha-value>)',
          border: 'rgb(var(--border-default-rgb) / <alpha-value>)',
          subtle: 'rgb(var(--border-strong-rgb) / <alpha-value>)',
        },
        brand: {
          primary: 'rgb(var(--accent-primary-rgb) / <alpha-value>)',
          hover: 'rgb(var(--accent-hover-rgb) / <alpha-value>)',
          glow: 'var(--accent-soft)',
        },
        signal: {
          cyan: 'rgb(var(--accent-primary-rgb) / <alpha-value>)',
          emerald: 'rgb(var(--status-success-rgb) / <alpha-value>)',
          rose: 'rgb(var(--status-danger-rgb) / <alpha-value>)',
        },
      },
      borderRadius: {
        panel: '10px',
        control: '6px',
        badge: '4px',
      },
      fontFamily: {
        sans: ['"IBM Plex Sans Arabic"', 'Cairo', '"Segoe UI"', 'system-ui', 'sans-serif'],
        mono: ['"JetBrains Mono"', '"Cascadia Code"', 'monospace'],
        arabic: ['"IBM Plex Sans Arabic"', 'Cairo', '"Segoe UI"', 'system-ui', 'sans-serif'],
      },
    },
  },
  plugins: [],
}
