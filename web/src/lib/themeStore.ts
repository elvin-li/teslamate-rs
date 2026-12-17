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

const DEFAULT_PALETTE = ['#1e4ed8', '#0f766e', '#475569', '#6366f1', '#b45309', '#94a3b8'];

function readThemePalette(): ThemePalette {
  if (typeof document === 'undefined') {
    return {
      isDark: true,
      text: '#eef2f8',
      muted: '#8b97ab',
      grid: 'rgba(255, 255, 255, 0.05)',
      accent: '#5b9bff',
      bg: '#090b10',
      surface: '#11141c',
      border: 'rgba(255, 255, 255, 0.08)',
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
    text: pick('--tm-text', isDark ? '#eef2f8' : '#0f172a'),
    muted: pick('--tm-muted', isDark ? '#8b97ab' : '#526071'),
    grid: pick('--tm-border-subtle', pick('--tm-grid-line', isDark ? 'rgba(255, 255, 255, 0.05)' : 'rgba(15, 23, 42, 0.055)')),
    accent: pick('--tm-accent', isDark ? '#5b9bff' : '#1e4ed8'),
    bg: pick('--tm-bg', isDark ? '#090b10' : '#f6f7f9'),
    surface: pick('--tm-surface', isDark ? '#11141c' : '#ffffff'),
    border: pick('--tm-border', isDark ? 'rgba(255, 255, 255, 0.08)' : 'rgba(15, 23, 42, 0.09)'),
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
