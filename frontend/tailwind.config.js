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
        obsidian: {
          canvas: "#080A0E",
          card: "#0F1218",
          hover: "#171C26",
          border: "#232A38",
          subtle: "#2F384B",
        },
        brand: {
          primary: "#F59E0B",
          hover: "#D97706",
          glow: "rgba(245, 158, 11, 0.16)",
        },
        signal: {
          cyan: "#06B6D4",
          emerald: "#10B981",
          rose: "#F43F5E",
        }
      },
      fontFamily: {
        sans: ['Cairo', 'Inter', '"IBM Plex Sans Arabic"', '"Segoe UI"', 'system-ui', 'sans-serif'],
        mono: ['"JetBrains Mono"', 'monospace'],
        arabic: ['Cairo', '"IBM Plex Sans Arabic"', '"Segoe UI"', 'system-ui', 'sans-serif'],
      }
    },
  },
  plugins: [],
}
