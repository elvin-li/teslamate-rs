import { ComponentChildren } from 'preact';
import type {
  ColumnarDataFrame,
  GlobalSettings,
  NormalizedPanel,
  PanelQueryResult,
  TimeRangeQuery,
} from '../../lib/api';
import {
  DynamicPanelConfig,
  ResolvedFieldConfig,
  TableColumn,
  TableRowFrame,
} from '../../lib/grafanaTransforms';
import { Lang, t, translateGrafanaLabel, translatePanelDescription, translateTimeFromBadge } from '../../lib/i18n';
import type { ThemeColors } from '../../lib/themeStore';

export const PALETTE = ['#2563eb', '#0d9488', '#64748b', '#6366f1', '#d97706', '#94a3b8'];

export function escHtml(v: unknown): string {
  return String(v ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export const NUMERIC_STATE_FALLBACK: Record<string, string> = {
  '0': 'online',
  '1': 'driving',
  '2': 'charging',
  '3': 'offline',
  '4': 'asleep',
  '5': 'online',
  '6': 'updating',
};

export type MobileSpan = 'full' | 'half' | 'third';

export interface PrecomputedPanelTransform {
  table: TableRowFrame;
  dynamicConfig: DynamicPanelConfig;
  dataFrames: ColumnarDataFrame[];
}

export interface GrafanaPanelProps {
  panel: NormalizedPanel;
  result?: PanelQueryResult;
  allPanelResults?: Record<string, PanelQueryResult>;
  precomputed?: PrecomputedPanelTransform;
  settings: GlobalSettings;
  vars: Record<string, string>;
  varTexts?: Record<string, string>;
  timeRangeMs?: { from_ms?: number; to_ms?: number };
  dashUid: string;
  lang: Lang;
  gridStyle?: Record<string, string>;
  panelHeightPx?: number;
  mobSpan?: MobileSpan;
  onOpenDrive?: (id: number) => void;
  onOpenCharge?: (id: number) => void;
  onOpenDashboard?: (
    uid: string,
    opts?: { vars?: Record<string, string>; timeRange?: TimeRangeQuery }
  ) => void;
  onOpenGeofenceLink?: (href: string) => void;
  onHoverTimeMs?: (tsMs: number | null) => void;
  querying?: boolean;
  queryErr?: string | null;
  onRetry?: () => void;
}

export interface GrafanaPanelBaseContext {
  panel: NormalizedPanel;
  title: string;
  table: TableRowFrame;
  colConfigs: ResolvedFieldConfig[];
  dynamicConfig: DynamicPanelConfig;
  dataFrames: ColumnarDataFrame[];
  settings: GlobalSettings;
  vars: Record<string, string>;
  varTexts: Record<string, string>;
  timeRangeMs?: { from_ms?: number; to_ms?: number };
  dashUid: string;
  lang: Lang;
  theme: ThemeColors;
  chartPalette: string[];
  chartHeight: number;
  panelW: number;
  isNarrow: boolean;
  isMobile: boolean;
  panelCls: string;
  gridStyle: Record<string, string>;
  infoOpen: boolean;
  popoverAlignLeft: boolean;
  onToggleInfo: () => void;
  partialError?: string | null;
  partialRefs?: string[];
  querying?: boolean;
}

export function resolvePanelFrames(
  result?: PanelQueryResult,
  allPanelResults?: Record<string, PanelQueryResult>
): ColumnarDataFrame[] {
  if (!result) return [];
  if (result.frames && result.frames.length > 0) return result.frames;
  if (result.shared_from_panel_id != null && allPanelResults) {
    return allPanelResults[String(result.shared_from_panel_id)]?.frames || [];
  }
  return result.frames || [];
}

export function replaceTitleVars(
  title: string,
  vars: Record<string, string>,
  varTexts: Record<string, string> = {}
): string {
  return title.replace(/\$\{?([a-zA-Z0-9_]+)(?::([^}]+))?\}?/g, (full, k, fmt) =>
    fmt === 'text' ? (varTexts[k] ?? vars[k] ?? full) : (vars[k] ?? full)
  );
}

export function interpolateRdYlGr(ratio: number, isDark = false): string {
  const t0 = Math.max(0, Math.min(1, ratio));
  const [r0, g0, b0, r1, g1, b1, u] = isDark
    ? t0 < 0.5
      ? [248, 113, 113, 245, 158, 11, t0 * 2]
      : [245, 158, 11, 52, 211, 153, (t0 - 0.5) * 2]
    : t0 < 0.5
    ? [225, 29, 72, 217, 119, 6, t0 * 2]
    : [217, 119, 6, 13, 148, 136, (t0 - 0.5) * 2];
  const r = Math.round(r0 + (r1 - r0) * u);
  const g = Math.round(g0 + (g1 - g0) * u);
  const b = Math.round(b0 + (b1 - b0) * u);
  return `rgb(${r},${g},${b})`;
}

export function splitValueUnit(val: string): [string, string] | null {
  const m = /^([-+]?[\d,]+(?:\.\d+)?)\s+(.+)$/.exec(val.trim());
  return m ? [m[1], m[2]] : null;
}

export function trimTrailingComma(val: string): string {
  return val.replace(/^\s*,\s*/, '').replace(/,\s*$/, '');
}

export function stripTrailingColon(val: string): string {
  return val.replace(/[:：]\s*$/, '');
}

export function resolveColLabel(fc: ResolvedFieldConfig, colName: string, lang: Lang): string {
  if (fc.displayName !== undefined) {
    if (fc.displayName === ' ' || fc.displayName === '') return fc.displayName;
    return translateGrafanaLabel(lang, fc.displayName);
  }
  const low = colName.trim().toLowerCase();
  if (low === '?column?' || low === 'coalesce') return '';
  return translateGrafanaLabel(lang, colName);
}

export function haversineMeters(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const R = 6_371_000;
  const toRad = Math.PI / 180;
  const dLat = (lat2 - lat1) * toRad;
  const dLon = (lon2 - lon1) * toRad;
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(lat1 * toRad) * Math.cos(lat2 * toRad) * Math.sin(dLon / 2) ** 2;
  return R * 2 * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

function renderInlineTextNodes(line: string, keyPrefix: string): ComponentChildren[] {
  const tokens: ComponentChildren[] = [];
  const re =
    /\*\*([^*]+)\*\*|<(b|strong)>([^<]*)<\/\2>|`([^`]+)`|<code>([^<]*)<\/code>|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|<a\s+[^>]*href=["'](https?:\/\/[^"']+)["'][^>]*>([^<]*)<\/a>/gi;
  let last = 0;
  let idx = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(line)) !== null) {
    if (m.index > last) {
      tokens.push(line.slice(last, m.index));
    }
    if (m[1] !== undefined) {
      tokens.push(<strong key={`${keyPrefix}-b-${idx++}`}>{m[1]}</strong>);
    } else if (m[3] !== undefined) {
      tokens.push(<strong key={`${keyPrefix}-hb-${idx++}`}>{m[3]}</strong>);
    } else if (m[4] !== undefined) {
      tokens.push(<code key={`${keyPrefix}-c-${idx++}`}>{m[4]}</code>);
    } else if (m[5] !== undefined) {
      tokens.push(<code key={`${keyPrefix}-hc-${idx++}`}>{m[5]}</code>);
    } else if (m[6] !== undefined && m[7] !== undefined) {
      tokens.push(
        <a key={`${keyPrefix}-m-${idx++}`} href={m[7]} target="_blank" rel="noopener noreferrer">
          {m[6]}
        </a>
      );
    } else if (m[8] !== undefined) {
      tokens.push(
        <a key={`${keyPrefix}-h-${idx++}`} href={m[8]} target="_blank" rel="noopener noreferrer">
          {m[9] || m[8]}
        </a>
      );
    }
    last = m.index + m[0].length;
  }
  if (last < line.length) {
    tokens.push(line.slice(last));
  }
  return tokens;
}

export function renderSafeGrafanaText(raw: string): ComponentChildren {
  const preBlocks: string[] = [];
  const withPlaceholders = raw
    .replace(/<pre[^>]*>([\s\S]*?)<\/pre>/gi, (_, inner) => {
      const token = `__GF_PRE_${preBlocks.length}__`;
      preBlocks.push(inner.replace(/<\/?code[^>]*>/gi, '').trim());
      return `\n${token}\n`;
    })
    .replace(/<br\s*\/?>/gi, '\n')
    .trim();
  const lines = withPlaceholders.split(/\r?\n/).filter((l) => l.trim().length > 0);
  return lines.map((line, i) => {
    const trimmed = line.trim();
    const preMatch = /^__GF_PRE_(\d+)__$/.exec(trimmed);
    if (preMatch) {
      return (
        <pre key={`pre-${i}`} class="gf-text-pre">
          <code>{preBlocks[Number(preMatch[1])] || ''}</code>
        </pre>
      );
    }
    return (
      <p key={i} class="mb-1">
        {renderInlineTextNodes(line.replace(/<\/?(p|div)>/gi, ''), `p-${i}`)}
      </p>
    );
  });
}

export function PanelHeader({
  title,
  description,
  timeFrom,
  lang,
  infoOpen,
  alignLeft,
  onToggleInfo,
  warning,
  warningRefs,
}: {
  title: string;
  description?: string | null;
  timeFrom?: string | null;
  lang: Lang;
  infoOpen: boolean;
  alignLeft?: boolean;
  onToggleInfo: () => void;
  warning?: string | null;
  warningRefs?: string[];
}) {
  const translatedDesc = description ? translatePanelDescription(lang, description) : description;
  const hasDesc = Boolean(translatedDesc && translatedDesc.trim().length > 0);
  const badge = translateTimeFromBadge(lang, timeFrom);
  if (!title && !hasDesc && !badge && !warning) return null;
  const warningLabel = warningRefs?.length
    ? `${t(lang, 'common.partial_data')} (${warningRefs.join(', ')})`
    : t(lang, 'common.partial_data');
  return (
    <div class="gf-panel-head">
      <div class="gf-panel-title">
        <span>{title}</span>
        {badge && <span class="gf-panel-time-badge">{badge}</span>}
      </div>
      {warning && (
        <span class="gf-panel-warn-badge" title={warning} role="status">
          {warningLabel}
        </span>
      )}
      {hasDesc && (
        <button
          type="button"
          class="gf-info-btn"
          aria-label="Panel description"
          title={translatedDesc || ''}
          onClick={(e) => {
            e.stopPropagation();
            onToggleInfo();
          }}
        >
          i
        </button>
      )}
      {hasDesc && infoOpen && (
        <div
          class="gf-info-popover"
          style={alignLeft ? { left: '0px', right: 'auto' } : { right: '0px' }}
          onClick={(e) => e.stopPropagation()}
        >
          {renderSafeGrafanaText(translatedDesc || '')}
        </div>
      )}
    </div>
  );
}

export function selectTargetColumns(
  columns: TableColumn[],
  resolvedConfigs: ResolvedFieldConfig[],
  reduceFieldsPat?: string
): number[] {
  const visible = columns
    .map((c, idx) => ({ c, idx, fc: resolvedConfigs[idx] }))
    .filter(({ fc }) => !fc.hidden);

  if (reduceFieldsPat && reduceFieldsPat !== '' && reduceFieldsPat !== '/.*/') {
    const m = /^\/(.*)\/([a-z]*)$/i.exec(reduceFieldsPat);
    try {
      const re = m ? new RegExp(m[1], m[2]) : new RegExp(reduceFieldsPat);
      const matched = visible.filter(({ c }) => re.test(c.name));
      if (matched.length > 0) return matched.map((x) => x.idx);
    } catch {
      // Ignore invalid regex patterns from custom dashboards.
    }
  }

  if (reduceFieldsPat === '/.*/') {
    const keep = visible.filter(
      ({ c, fc }) =>
        c.kind !== 'time' ||
        fc.unit === 'dateTimeAsLocal' ||
        Boolean(fc.unit && fc.unit.startsWith('time:'))
    );
    if (keep.length > 0) return keep.map((x) => x.idx);
  }

  const numericCols = visible.filter(({ c }) => c.kind === 'number');
  if (numericCols.length > 0) {
    const withoutDummyTime = numericCols.filter(({ c }) => c.name !== 'time');
    return (withoutDummyTime.length > 0 ? withoutDummyTime : numericCols).map((x) => x.idx);
  }
  const nonTime = visible.filter(({ c }) => c.kind !== 'time');
  return nonTime.length > 0 ? nonTime.map((x) => x.idx) : visible.slice(0, 1).map((x) => x.idx);
}

function lookupDataField(
  columns: TableColumn[],
  row: any[],
  rawFieldExpr: string,
  encode = true
): string {
  const cleanName = rawFieldExpr.replace(/\.(numeric|text|raw|percent)$/i, '');
  const idx = columns.findIndex((c) => c.name === cleanName || c.name === rawFieldExpr);
  if (idx < 0 || row[idx] == null) return '';
  const s = String(row[idx]);
  return encode ? encodeURIComponent(s) : s;
}

export function resolveDataLinkUrl(
  rawUrl: string,
  row: any[],
  columns: TableColumn[],
  cellVal: any,
  vars: Record<string, string>,
  dashUid: string,
  timeRangeMs?: { from_ms?: number; to_ms?: number }
): string | null {
  const timeQs =
    timeRangeMs?.from_ms != null && timeRangeMs?.to_ms != null
      ? `from=${timeRangeMs.from_ms}&to=${timeRangeMs.to_ms}`
      : 'from=now-90d&to=now';
  const encodeOpt = (val: string, fmt?: string) =>
    fmt && /(?:raw|percentencode)/i.test(fmt) ? (fmt.toLowerCase().includes('raw') ? val : encodeURIComponent(val)) : encodeURIComponent(val);

  const resolved = rawUrl
    .replace(/\$\{__url_time_range\}/g, timeQs)
    .replace(/\$\{__dashboard\.uid\}/g, () => encodeURIComponent(dashUid))
    .replace(/\$\{__data\.fields\["([^"]+)"\](?:[.:]([^}]+))?\}/g, (_, name, fmt) =>
      lookupDataField(columns, row, name, !fmt?.toLowerCase().includes('raw'))
    )
    .replace(/\$\{__data\.fields\['([^']+)'\](?:[.:]([^}]+))?\}/g, (_, name, fmt) =>
      lookupDataField(columns, row, name, !fmt?.toLowerCase().includes('raw'))
    )
    .replace(/\$\{__data\.fields\[([^\]"']+)\](?:[.:]([^}]+))?\}/g, (_, name, fmt) =>
      lookupDataField(columns, row, name, !fmt?.toLowerCase().includes('raw'))
    )
    .replace(/\$\{__data\.fields\.([^}:]+)(?:[.:]([^}]+))?\}/g, (_, name, fmt) =>
      lookupDataField(columns, row, name, !fmt?.toLowerCase().includes('raw'))
    )
    .replace(/\$\{__value(?:\.raw|\.numeric|\.text)?(?::([^}]+))?\}/g, (_, fmt) =>
      cellVal != null ? encodeOpt(String(cellVal), fmt) : ''
    )
    .replace(/\$\{([a-zA-Z0-9_]+)(?::([^}]+))?\}/g, (full, k, fmt) => {
      if (vars[k] == null) return full;
      if (fmt && fmt.toLowerCase() === 'queryparam') {
        return `var-${encodeURIComponent(k)}=${encodeURIComponent(vars[k])}`;
      }
      return encodeOpt(vars[k], fmt);
    })
    .replace(/\$([a-zA-Z_][a-zA-Z0-9_]*)\b/g, (full, k) =>
      vars[k] != null ? encodeURIComponent(vars[k]) : full
    )
    .trim();

  if (!resolved || resolved.startsWith('//') || resolved.startsWith('/\\') || resolved.startsWith('\\')) {
    return null;
  }
  if (resolved.startsWith('#') || resolved.startsWith('/')) {
    return resolved;
  }
  try {
    const base = typeof window !== 'undefined' ? window.location.href : 'https://localhost/';
    const u = new URL(resolved, base);
    if (u.protocol === 'http:' || u.protocol === 'https:') {
      return resolved;
    }
  } catch {
    return null;
  }
  return null;
}

export function interpolateCellName(
  pattern: string | undefined,
  row: any[],
  fallbackName: string,
  lang: Lang
): string {
  if (pattern === undefined) return translateGrafanaLabel(lang, fallbackName);
  const replaced = pattern.replace(/\$\{?__cell_(\d+)\}?/g, (_, i) => {
    const idx = Number(i);
    return row[idx] != null ? String(row[idx]) : '';
  });
  return translateGrafanaLabel(lang, replaced.trim() || fallbackName);
}
