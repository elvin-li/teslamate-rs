import { useEffect, useState } from 'preact/hooks';

export interface ThemePalette {
  isDark: boolean;
  text: string;
  muted: string;
  grid: string;
  accent: string;
  bg: string;
  surface: string;
  border: string;
  palette: string[];
}

export type ThemeColors = ThemePalette;

const DEFAULT_PALETTE = ['#2563eb', '#0d9488', '#64748b', '#6366f1', '#d97706', '#94a3b8'];

function readThemePalette(): ThemePalette {
  if (typeof document === 'undefined') {
    return {
      isDark: true,
      text: '#e2e8f0',
      muted: '#94a3b8',
      grid: 'rgba(148, 163, 184, 0.14)',
      accent: '#14b8a6',
      bg: '#0e1219',
      surface: '#181e28',
      border: '#2e3848',
      palette: DEFAULT_PALETTE,
    };
  }
  const el = document.documentElement;
  const isDark = el.getAttribute('data-theme') !== 'light';
  const cs = getComputedStyle(el);
  const pick = (name: string, fb: string) => cs.getPropertyValue(name).trim() || fb;
  const custom = [1, 2, 3, 4, 5, 6]
    .map((n) => cs.getPropertyValue(`--tm-chart-${n}`).trim())
    .filter((v) => v.length > 0);
  return {
    isDark,
    text: pick('--tm-text', isDark ? '#e2e8f0' : '#0f172a'),
    muted: pick('--tm-muted', isDark ? '#94a3b8' : '#64748b'),
    grid: pick('--tm-border-subtle', pick('--tm-grid-line', isDark ? 'rgba(148,163,184,0.14)' : 'rgba(15,23,42,0.08)')),
    accent: pick('--tm-accent', isDark ? '#14b8a6' : '#0d9488'),
    bg: pick('--tm-bg', isDark ? '#0e1219' : '#f7f9fc'),
    surface: pick('--tm-surface', isDark ? '#181e28' : '#ffffff'),
    border: pick('--tm-border', isDark ? '#2e3848' : '#e2e8f0'),
    palette: custom.length >= 4 ? custom : DEFAULT_PALETTE,
  };
}

let cachedPalette: ThemePalette = readThemePalette();
const listeners = new Set<() => void>();
let observerInstalled = false;

function ensureObserver() {
  if (observerInstalled || typeof document === 'undefined') return;
  observerInstalled = true;
  const obs = new MutationObserver(() => {
    cachedPalette = readThemePalette();
    listeners.forEach((fn) => fn());
  });
  obs.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-theme', 'data-style-theme'],
  });
}

export function useThemeColors(): ThemePalette {
  const [pal, setPal] = useState<ThemePalette>(() => {
    cachedPalette = readThemePalette();
    return cachedPalette;
  });

  useEffect(() => {
    ensureObserver();
    const sync = () => setPal(cachedPalette);
    listeners.add(sync);
    return () => {
      listeners.delete(sync);
    };
  }, []);

  return pal;
}
