import { fmtPress } from '../lib/api';
import type { Lang } from '../lib/i18n';

export function TeslaBrandEmblem({ size = 24 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      style={{ display: 'block', flexShrink: 0 }}
      aria-hidden="true"
    >
      <rect x="2" y="2" width="28" height="28" rx="8" fill="var(--tm-accent, #2563eb)" />
      <path
        d="M8.5 11.2C11.2 9.4 20.8 9.4 23.5 11.2L22.2 13.6C19.8 12.6 17.8 12.4 16 12.4C14.2 12.4 12.2 12.6 9.8 13.6L8.5 11.2Z"
        fill="#ffffff"
      />
      <path d="M14.2 13.8H17.8L16.5 23.2H15.5L14.2 13.8Z" fill="#ffffff" />
      <circle cx="24.5" cy="7.5" r="2.2" fill="#10b981" />
    </svg>
  );
}

function paintSwatchHex(exteriorColor?: string | null): string {
  const c = (exteriorColor || '').toLowerCase();
  if (c.includes('white')) return '#f8fafc';
  if (c.includes('black')) return '#1e293b';
  if (c.includes('blue')) return '#2563eb';
  if (c.includes('red')) return '#dc2626';
  if (c.includes('quick')) return '#cbd5e1';
  if (c.includes('silver') || c.includes('grey') || c.includes('gray')) return '#64748b';
  return '#64748b';
}

function stateDotColor(state?: string | null): string | null {
  const st = (state || '').toLowerCase();
  if (st === 'charging') return '#10b981';
  if (st === 'driving') return '#f59e0b';
  if (st === 'asleep') return '#6366f1';
  if (st === 'online') return '#3b82f6';
  return null;
}

export function TeslaVehicleSvg({
  model,
  exteriorColor,
  state,
  width = 84,
}: {
  model?: string | null;
  exteriorColor?: string | null;
  state?: string | null;
  width?: number;
}) {
  const mRaw = (model || 'Y').toUpperCase().trim();
  const isTruck = mRaw.includes('CYBER') || mRaw === 'CT';
  const isSuv = mRaw === 'Y' || mRaw === 'X' || isTruck;
  const badge = isTruck ? 'CT' : mRaw.slice(0, 2) || 'EV';
  const swatch = paintSwatchHex(exteriorColor);
  const dot = stateDotColor(state);
  const iconSize = Math.max(30, Math.round(width * 0.58));
  const tileH = Math.max(34, Math.round(width * 0.56));

  return (
    <div
      class="tm-vehicle-tile"
      style={{ width: `${width}px`, height: `${tileH}px` }}
      aria-label={`Tesla Model ${badge}`}
    >
      {/* Flat Figma-authored Model Y/X crossover & Model 3/S sedan silhouettes — zero gradients */}
      <svg
        width={iconSize}
        height={iconSize}
        viewBox="0 0 96 96"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        style={{ display: 'block', flexShrink: 0 }}
        aria-hidden="true"
      >
        {isSuv ? (
          <>
            <path
              d="M7 48L13 42L23 31C27 27 32 25 39 25H49C55 25 60 28 65 33L75 43L85 47C88 48 90 51 90 55V62C90 65 87 67 81 68H80C80 61 76 55 69 55C62 55 58 60 58 67L36 65C36 58 32 53 25 53C18 53 14 58 14 64L9 63C7 62 6 60 6 57L7 48Z"
              fill="var(--tm-vehicle-body, #1e293b)"
            />
            <path d="M18 42L27 33C30 30 33 29 38 29H40V43L18 42Z" fill="var(--tm-accent, #2563eb)" />
            <path d="M44 29H49C53 29 57 32 61 36L67 43H44V29Z" fill="var(--tm-accent, #2563eb)" />
            <path d="M61 30L67 35L75 43L71 46L64 37L58 30H61Z" fill="var(--tm-accent, #2563eb)" />
            <circle cx="25" cy="65" r="10" fill="var(--tm-vehicle-body, #1e293b)" />
            <circle cx="25" cy="65" r="4" stroke="var(--tm-accent, #2563eb)" strokeWidth="2" />
            <circle cx="69" cy="67" r="10" fill="var(--tm-vehicle-body, #1e293b)" />
            <circle cx="69" cy="67" r="4" stroke="var(--tm-accent, #2563eb)" strokeWidth="2" />
            <path d="M79 50L87 52V54L79 53V50Z" fill="var(--tm-accent, #2563eb)" />
          </>
        ) : (
          <>
            <path
              d="M8 49C8.66667 47 10.6667 45.6667 14 45L23 43L34 32C36.6667 29.3333 40.3333 28 45 28H53C57 28 60.6667 29.6667 64 33L74 43L84 47C87.3333 48.3333 89.3333 51 90 55V62C90 64.6667 88.3333 66.6667 85 68L80 69L79 65C79 58 75 53 68 53C61 53 57 58 57 65V69L35 68V65C35 59 31 54 25 54C19 54 15 59 15 65V66L10 64C8 63.3333 7 61.6667 7 59L8 49Z"
              fill="var(--tm-vehicle-body, #1e293b)"
            />
            <path d="M28 43L37 34C38.3333 32.6667 40.3333 32 43 32H46L48 43H28Z" fill="var(--tm-accent, #2563eb)" />
            <path d="M50 32H53C55.6667 32 58.3333 33.3333 61 36L68 43H52L50 32Z" fill="var(--tm-accent, #2563eb)" />
            <path d="M77 49L85 52L86 55L77 53V49Z" fill="var(--tm-accent, #2563eb)" />
            <circle cx="25" cy="65" r="8.5" fill="var(--tm-vehicle-body, #1e293b)" />
            <circle cx="25" cy="65" r="3.5" stroke="var(--tm-accent, #2563eb)" strokeWidth="2" />
            <circle cx="68" cy="65" r="9.5" fill="var(--tm-vehicle-body, #1e293b)" />
            <circle cx="68" cy="65" r="4" stroke="var(--tm-accent, #2563eb)" strokeWidth="2" />
          </>
        )}
      </svg>
      <span
        class="tm-vehicle-paint-dot"
        style={{ backgroundColor: swatch }}
        title={exteriorColor || undefined}
      />
      <span class="tm-vehicle-model-tag">{badge}</span>
      {dot && <span class="tm-vehicle-state-dot" style={{ backgroundColor: dot }} />}
    </div>
  );
}

function pressureHealth(bar: number | null | undefined): {
  color: string;
  stroke: string;
} {
  if (bar == null || Number.isNaN(bar)) {
    return { color: 'var(--tm-muted, #64748b)', stroke: '#64748b' };
  }
  if (bar < 2.3) {
    return { color: '#ef4444', stroke: '#ef4444' };
  }
  if (bar < 2.6 || bar > 3.35) {
    return { color: '#d97706', stroke: '#f59e0b' };
  }
  return { color: 'var(--tm-text, #0f172a)', stroke: '#10b981' };
}

export function TpmsChassisWidget({
  fl,
  fr,
  rl,
  rr,
  unit,
  lang = 'zh',
  compact = false,
}: {
  fl: number | null | undefined;
  fr: number | null | undefined;
  rl: number | null | undefined;
  rr: number | null | undefined;
  unit: 'bar' | 'psi';
  lang?: Lang;
  compact?: boolean;
}) {
  const cFl = pressureHealth(fl);
  const cFr = pressureHealth(fr);
  const cRl = pressureHealth(rl);
  const cRr = pressureHealth(rr);

  const lFl = lang === 'zh' ? '左前' : 'FL';
  const lFr = lang === 'zh' ? '右前' : 'FR';
  const lRl = lang === 'zh' ? '左后' : 'RL';
  const lRr = lang === 'zh' ? '右后' : 'RR';

  function TireReadout({
    label,
    val,
    health,
    align,
  }: {
    label: string;
    val: number | null | undefined;
    health: ReturnType<typeof pressureHealth>;
    align: 'left' | 'right';
  }) {
    return (
      <div class={`tm-tpms-readout is-${align}`}>
        <div class="tm-tpms-label-row">
          <span class="tm-tpms-dot" style={{ backgroundColor: health.stroke }} />
          <span class="tm-tpms-pos">{label}</span>
        </div>
        <strong class="is-tabular tm-tpms-val" style={{ color: health.color }}>
          {fmtPress(val, unit)}
        </strong>
      </div>
    );
  }

  return (
    <div class={`tm-tpms-widget ${compact ? 'is-compact' : ''}`}>
      <div class="tm-tpms-side">
        <TireReadout label={lFl} val={fl} health={cFl} align="right" />
        <TireReadout label={lRl} val={rl} health={cRl} align="right" />
      </div>

      {/* Flat Figma-authored top-down aerodynamic TPMS chassis schematic */}
      <svg
        class="tm-tpms-chassis"
        width={compact ? 58 : 70}
        height={compact ? 96 : 116}
        viewBox="0 0 120 200"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        aria-hidden="true"
      >
        <path
          d="M24 42H16C14.3431 42 13 43.3431 13 45V71C13 72.6569 14.3431 74 16 74H24C25.6569 74 27 72.6569 27 71V45C27 43.3431 25.6569 42 24 42Z"
          fill="var(--tm-vehicle-body, #28333f)"
          stroke={cFl.stroke}
          strokeWidth="2.5"
        />
        <path
          d="M104 42H96C94.3431 42 93 43.3431 93 45V71C93 72.6569 94.3431 74 96 74H104C105.657 74 107 72.6569 107 71V45C107 43.3431 105.657 42 104 42Z"
          fill="var(--tm-vehicle-body, #28333f)"
          stroke={cFr.stroke}
          strokeWidth="2.5"
        />
        <path
          d="M24 132H16C14.3431 132 13 133.343 13 135V161C13 162.657 14.3431 164 16 164H24C25.6569 164 27 162.657 27 161V135C27 133.343 25.6569 132 24 132Z"
          fill="var(--tm-vehicle-body, #28333f)"
          stroke={cRl.stroke}
          strokeWidth="2.5"
        />
        <path
          d="M104 132H96C94.3431 132 93 133.343 93 135V161C93 162.657 94.3431 164 96 164H104C105.657 164 107 162.657 107 161V135C107 133.343 105.657 132 104 132Z"
          fill="var(--tm-vehicle-body, #28333f)"
          stroke={cRr.stroke}
          strokeWidth="2.5"
        />
        <path
          d="M44 12C33 13 27 21 25 34C23 48 24 67 25 83V151C25 167 28 180 37 185C46 190 74 190 83 185C92 180 95 167 95 151V83C96 67 97 48 95 34C93 21 87 13 76 12C66 10 54 10 44 12Z"
          fill="var(--tm-surface-2, #e2e8f0)"
          stroke="var(--tm-border-strong, #94a3b8)"
          strokeWidth="2"
        />
        <path
          d="M39 61C53 57 67 57 81 61L85 86L84 137C68 143 52 143 36 137L35 86L39 61Z"
          fill="var(--tm-muted, #64748b)"
          fillOpacity="0.28"
        />
        <path
          d="M35 86C51.6667 82.6667 68.3333 82.6667 85 86M36 126C52 130 68 130 84 126"
          stroke="var(--tm-surface, #ffffff)"
          strokeOpacity="0.7"
          strokeWidth="3"
        />
        <path
          d="M35 45C51.6667 41 68.3333 41 85 45M36 160C52 164 68 164 84 160"
          stroke="var(--tm-border-strong, #94a3b8)"
          strokeOpacity="0.75"
          strokeWidth="1.6"
          strokeLinecap="round"
        />
      </svg>

      <div class="tm-tpms-side">
        <TireReadout label={lFr} val={fr} health={cFr} align="left" />
        <TireReadout label={lRr} val={rr} health={cRr} align="left" />
      </div>
    </div>
  );
}

export function StatusPill({
  title,
  tone,
  children,
}: {
  title: string;
  tone: 'info' | 'danger' | 'success' | 'warning' | 'neutral';
  children: any;
}) {
  return (
    <span class={`tm-status-pill is-${tone} has-tooltip-top`} data-tooltip={title} title={title}>
      {children}
    </span>
  );
}

export type NavIconName =
  | 'home'
  | 'report'
  | 'overview'
  | 'drives'
  | 'stats'
  | 'trip'
  | 'timeline'
  | 'states'
  | 'drive-detail'
  | 'battery'
  | 'soc'
  | 'charges'
  | 'charge-stats'
  | 'vampire'
  | 'range'
  | 'charge-detail'
  | 'efficiency'
  | 'temp'
  | 'calendar'
  | 'mileage'
  | 'map'
  | 'pin'
  | 'update'
  | 'geofence'
  | 'database'
  | 'settings'
  | 'sun'
  | 'moon'
  | 'globe'
  | 'chevron-left'
  | 'chevron-right'
  | 'menu'
  | 'close';

export function NavIcon({ name, size = 16 }: { name: NavIconName; size?: number }) {
  const paths: Record<NavIconName, string> = {
    home: 'M3 10.5L12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1v-9.5Z',
    report: 'M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8l-6-6Zm0 0v6h6M8 17v-3m4 3v-6m4 6v-4',
    overview: 'M4 4h7v7H4V4Zm9 0h7v7h-7V4ZM4 13h7v7H4v-7Zm9 0h7v7h-7v-7Z',
    drives: 'M3 17h2l1.5-5h11L19 17h2M6 17a2 2 0 1 0 4 0m4 0a2 2 0 1 0 4 0M5 12l2-5h10l2 5',
    stats: 'M4 20h16M7 16v-4m5 4V8m5 8v-6',
    trip: 'M4 19L10 5l4 8 6-9',
    timeline: 'M4 6h16M4 12h10M4 18h14',
    states: 'M3 12h4l3-7 4 14 3-7h4',
    'drive-detail': 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14Zm10 16-4.3-4.3',
    battery: 'M4 7h14a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2Zm18 3v4M7 12h6',
    soc: 'M13 3L6 14h5l-1 7 7-11h-5l1-7Z',
    charges: 'M9 3v4m6-4v4M6 7h12v4a6 6 0 0 1-12 0V7Zm6 10v4',
    'charge-stats': 'M4 19V5m0 14h16M8 15l3-4 3 2 4-6',
    vampire: 'M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z',
    range: 'M12 13l4-4M4.6 17A9 9 0 1 1 19.4 17',
    'charge-detail': 'M13 3L7 13h5l-1 8 6-10h-5l1-8Z',
    efficiency: 'M12 3v3m6.4.6-2.1 2.1M21 12h-3M6 12H3m4.7-3.3L5.6 6.6M7 17h10l-1.5-4h-7L7 17Z',
    temp: 'M14 14.76V5a2 2 0 1 0-4 0v9.76a4 4 0 1 0 4 0Z',
    calendar: 'M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Zm11-2v4M8 2v4m-5 4h18',
    mileage: 'M4 16l4-8h8l4 8M12 6v2m-2 5h4',
    map: 'M3 6l6-2 6 2 6-2v14l-6 2-6-2-6 2V6Zm6-2v14m6-12v14',
    pin: 'M12 21s-6-5.4-6-11a6 6 0 1 1 12 0c0 5.6-6 11-6 11Zm0-9a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z',
    update: 'M12 3v12m0 0-4-4m4 4 4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2',
    geofence: 'M12 12m-3 0a3 3 0 1 0 6 0a3 3 0 1 0-6 0M12 12m-8 0a8 8 0 1 0 16 0a8 8 0 1 0-16 0',
    database: 'M12 3c4.4 0 8 1.3 8 3s-3.6 3-8 3-8-1.3-8-3 3.6-3 8-3Zm8 6c0 1.7-3.6 3-8 3s-8-1.3-8-3m16 6c0 1.7-3.6 3-8 3s-8-1.3-8-3V6',
    settings: 'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm7.4-2.5a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V19a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H5a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3H11a1.7 1.7 0 0 0 1-1.5V5a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9V11a1.7 1.7 0 0 0 1.5 1H19a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5.5Z',
    sun: 'M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8Zm0-13v2m0 14v2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M3 12h2m14 0h2M4.9 19.1l1.4-1.4m11.4-11.4 1.4-1.4',
    moon: 'M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z',
    globe: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20ZM2 12h20M12 2a15 15 0 0 1 4 10 15 15 0 0 1-4 10 15 15 0 0 1-4-10 15 15 0 0 1 4-10Z',
    'chevron-left': 'M15 18l-6-6 6-6',
    'chevron-right': 'M9 18l6-6-6-6',
    menu: 'M4 6h16M4 12h16M4 18h16',
    close: 'M6 6l12 12M6 18L18 6',
  };

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      style={{ display: 'block', flexShrink: 0 }}
      aria-hidden="true"
    >
      <path d={paths[name] || paths.overview} />
    </svg>
  );
}
