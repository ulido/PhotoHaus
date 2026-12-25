/** @type {import('tailwindcss').Config} */
module.exports = {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  darkMode: ["class", '[data-theme="dark"]'],
  theme: {
    extend: {
      colors: {
        canvas: "var(--bg-canvas)",
        surface: "var(--bg-surface)",
        subtle: "var(--bg-subtle)",
        ink: "var(--text-primary)",
        muted: "var(--text-secondary)",
        line: "var(--border-subtle)",
        accent: "var(--accent-primary)",
        "accent-hover": "var(--accent-hover)",
        "accent-soft": "var(--accent-soft)",
        warn: "var(--warn-bg)",
        "warn-ink": "var(--warn-text)",
        danger: "var(--danger-primary)",
      },
      fontFamily: {
        sans: [
          "-apple-system",
          "BlinkMacSystemFont",
          '"SF Pro Text"',
          '"Segoe UI"',
          "Roboto",
          "Helvetica",
          "Arial",
          "sans-serif",
        ],
      },
    },
  },
  plugins: [],
};
