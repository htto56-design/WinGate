/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  darkMode: ["class", '[data-theme="dark"]'],
  theme: {
    extend: {
      fontFamily: {
        sans: [
          "-apple-system",
          "BlinkMacSystemFont",
          '"Segoe UI Variable"',
          '"Microsoft YaHei UI"',
          '"PingFang SC"',
          "sans-serif",
        ],
      },
      colors: {
        canvas: "var(--bg-canvas)",
        sidebar: "var(--bg-sidebar)",
        surface: "var(--bg-surface)",
        "surface-hover": "var(--bg-surface-hover)",
        hairline: "var(--border-hairline)",
        ink: "var(--text-primary)",
        "ink-secondary": "var(--text-secondary)",
        accent: "var(--accent)",
        "accent-hover": "var(--accent-hover)",
        "status-green": "var(--status-green)",
        "status-amber": "var(--status-amber)",
        "status-red": "var(--status-red)",
      },
      borderRadius: {
        card: "12px",
        control: "8px",
        pill: "999px",
      },
      transitionTimingFunction: {
        spring: "cubic-bezier(0.22, 1, 0.36, 1)",
      },
    },
  },
  plugins: [],
};
