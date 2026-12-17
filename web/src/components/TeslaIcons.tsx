import { CarInfo, fmtPress } from '../lib/api';
import type { Lang } from '../lib/i18n';
import carYJuniperWhite from '../assets/cars/y-juniper-white.webp';
import carYJuniperGrey from '../assets/cars/y-juniper-grey.webp';
import carYLegacyGrey from '../assets/cars/y-legacy-grey.webp';
import carYLegacyWhite from '../assets/cars/y-legacy-white.webp';
import car3HighlandSilver from '../assets/cars/3-highland-silver.webp';
import car3LegacyGrey from '../assets/cars/3-legacy-grey.webp';
import carSRefreshGrey from '../assets/cars/s-refresh-grey.webp';
import carSLegacyGrey from '../assets/cars/s-legacy-grey.webp';
import carXRefreshGrey from '../assets/cars/x-refresh-grey.webp';
import carXLegacyGrey from '../assets/cars/x-legacy-grey.webp';
import carCtSteel from '../assets/cars/ct-steel.webp';

export function TeslaBrandEmblem({ size = 24 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      class="tm-brand-emblem"
      style={{ display: 'block', flexShrink: 0 }}
      aria-hidden="true"
    >
      <path
        d="M5.2 8.9C9.8 6.1 22.2 6.1 26.8 8.9L25.4 11.4C22.4 10.1 19.3 9.7 16 9.7C12.7 9.7 9.6 10.1 6.6 11.4L5.2 8.9Z"
        fill="currentColor"
      />
      <path
        d="M6.8 12.6C10.1 11.3 13 11 16 11C19 11 21.9 11.3 25.2 12.6L24.5 14C22.1 13.1 20.1 12.8 18.2 12.8L16.5 26.8H15.5L13.8 12.8C11.9 12.8 9.9 13.1 7.5 14L6.8 12.6Z"
        fill="currentColor"
      />
    </svg>
  );
}

export type TeslaModelKey = 'S' | '3' | 'X' | 'Y' | 'CT';

export type TeslaGenerationKey =
  | 'Y-juniper'
  | 'Y-legacy'
  | '3-highland'
  | '3-legacy'
  | 'S-refresh'
  | 'S-legacy'
  | 'X-refresh'
  | 'X-legacy'
  | 'CT';

const VIN_YEAR_MAP: Record<string, number> = {
  A: 2010, B: 2011, C: 2012, D: 2013, E: 2014, F: 2015, G: 2016, H: 2017,
  J: 2018, K: 2019, L: 2020, M: 2021, N: 2022, P: 2023, R: 2024, S: 2025,
  T: 2026, V: 2027, W: 2028, X: 2029, Y: 2030,
};

export function decodeVinYear(vin?: string | null): number | null {
  if (!vin || vin.length < 10) return null;
  return VIN_YEAR_MAP[vin[9].toUpperCase()] ?? null;
}

export function normalizeTeslaModel(model?: string | null): TeslaModelKey {
  const m = (model || 'Y').toUpperCase().trim();
  if (m.includes('CYBER') || m === 'CT') return 'CT';
  if (m === 'S' || m.includes('MODELS')) return 'S';
  if (m === 'X' || m.includes('MODELX')) return 'X';
  if (m === '3' || m.includes('MODEL3')) return '3';
  return 'Y';
}

export function isModelYL(
  model?: string | null,
  wheelType?: string | null,
  marketingName?: string | null
): boolean {
  if (normalizeTeslaModel(model) !== 'Y') return false;
  const wt = (wheelType || '').toLowerCase();
  const mk = (marketingName || '').toLowerCase();
  return wt.includes('machina') || /\by\s*l\b|\byl\b/.test(mk);
}

export function formatTeslaModelLabel(
  car: Pick<CarInfo['car'], 'model' | 'wheel_type' | 'marketing_name' | 'trim_badging'>
): string {
  if (normalizeTeslaModel(car.model) === 'CT') return 'Cybertruck';
  if (isModelYL(car.model, car.wheel_type, car.marketing_name)) {
    return 'Model Y L';
  }
  const sub = car.marketing_name || car.trim_badging || '';
  return `Model ${car.model || '?'}${sub ? ` ${sub}` : ''}`;
}

export function detectTeslaGeneration(
  model?: string | null,
  vin?: string | null,
  marketingName?: string | null,
  wheelType?: string | null
): TeslaGenerationKey {
  const mKey = normalizeTeslaModel(model);
  const yr = decodeVinYear(vin);
  const mk = (marketingName || '').toLowerCase();

  switch (mKey) {
    case 'CT':
      return 'CT';
    case 'Y':
      return isModelYL(model, wheelType, marketingName) ||
        (yr != null && yr >= 2025) ||
        mk.includes('juniper')
        ? 'Y-juniper'
        : 'Y-legacy';
    case '3':
      return (yr != null && yr >= 2024) || mk.includes('highland') ? '3-highland' : '3-legacy';
    case 'S':
      return (yr != null && yr >= 2021) || mk.includes('plaid') || mk.includes('lr+')
        ? 'S-refresh'
        : 'S-legacy';
    case 'X':
      return (yr != null && yr >= 2021) || mk.includes('plaid') ? 'X-refresh' : 'X-legacy';
  }
}

function resolveVehiclePortrait(
  gen: TeslaGenerationKey,
  exteriorColor?: string | null
): { src: string; filter: string } {
  const c = (exteriorColor || '').toLowerCase();
  const isWhite = c.includes('white') || c.includes('pearl');
  const isBlue = c.includes('blue') || c.includes('glacier');
  const isRed = c.includes('red') || c.includes('ultra') || c.includes('crimson');
  const isBlack = c.includes('black') || c.includes('obsidian');
  const isQuicksilver = c.includes('quick') || (c.includes('silver') && !c.includes('midnight'));

  let src: string;
  let baseIsWhite = false;
  switch (gen) {
    case 'Y-juniper':
      if (isWhite) {
        src = carYJuniperWhite;
        baseIsWhite = true;
      } else {
        src = carYJuniperGrey;
      }
      break;
    case 'Y-legacy':
      if (isWhite) {
        src = carYLegacyWhite;
        baseIsWhite = true;
      } else {
        src = carYLegacyGrey;
      }
      break;
    case '3-highland':
      src = car3HighlandSilver;
      break;
    case '3-legacy':
      src = car3LegacyGrey;
      break;
    case 'S-refresh':
      src = carSRefreshGrey;
      break;
    case 'S-legacy':
      src = carSLegacyGrey;
      break;
    case 'X-refresh':
      src = carXRefreshGrey;
      break;
    case 'X-legacy':
      src = carXLegacyGrey;
      break;
    case 'CT':
      src = carCtSteel;
      break;
  }

  let tint = '';
  if (isWhite && !baseIsWhite) {
    tint = 'brightness(1.24) contrast(0.94)';
  } else if (isQuicksilver && gen !== '3-highland' && gen !== 'CT') {
    tint = 'brightness(1.2) contrast(0.95)';
  } else if (isBlue) {
    tint = 'sepia(0.85) hue-rotate(175deg) saturate(2.4) brightness(0.96)';
  } else if (isRed) {
    tint = 'sepia(0.9) hue-rotate(-32deg) saturate(2.6) brightness(0.92)';
  } else if (isBlack) {
    tint = 'brightness(0.72) contrast(1.14)';
  }

  return {
    src,
    filter: tint || 'drop-shadow(0 2px 5px rgba(15, 23, 42, 0.12))',
  };
}

export function TeslaVehicleSvg({
  model,
  exteriorColor,
  vin,
  marketingName,
  wheelType,
  width = 112,
}: {
  model?: string | null;
  exteriorColor?: string | null;
  vin?: string | null;
  marketingName?: string | null;
  wheelType?: string | null;
  state?: string | null;
  width?: number;
}) {
  const mKey = normalizeTeslaModel(model);
  const gen = detectTeslaGeneration(model, vin, marketingName, wheelType);
  const { src, filter } = resolveVehiclePortrait(gen, exteriorColor);
  const imgW = width < 70 ? Math.max(36, width) : Math.max(92, width);
  const imgH = Math.round(imgW * 0.5);
  const label = isModelYL(model, wheelType, marketingName)
    ? 'Tesla Model Y L'
    : mKey === 'CT'
    ? 'Tesla Cybertruck'
    : `Tesla Model ${mKey}`;

  return (
    <div
      class="tm-vehicle-tile"
      title={exteriorColor ? `${label} · ${exteriorColor}` : label}
      aria-label={label}
    >
      <img
        src={src}
        alt={label}
        width={imgW}
        height={imgH}
        class="tm-vehicle-photo"
        style={{ width: `${imgW}px`, height: `${imgH}px`, filter }}
        decoding="async"
      />
    </div>
  );
}

function pressureHealth(bar: number | null | undefined): {
  color: string;
  stroke: string;
} {
  if (bar == null || Number.isNaN(bar)) {
    return { color: 'var(--tm-muted, #64748b)', stroke: 'var(--tm-muted, #64748b)' };
  }
  if (bar < 2.3) {
    return { color: 'var(--tm-status-danger-fg, #dc2626)', stroke: 'var(--tm-status-danger-fg, #dc2626)' };
  }
  if (bar < 2.6 || bar > 3.35) {
    return { color: 'var(--tm-status-warning-fg, #d97706)', stroke: 'var(--tm-status-warning-fg, #d97706)' };
  }
  return { color: 'var(--tm-text, #0f172a)', stroke: 'var(--tm-status-success-fg, #059669)' };
}

function TireReadout({
  label,
  val,
  unit,
  health,
  align,
}: {
  label: string;
  val: number | null | undefined;
  unit: 'bar' | 'psi';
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

export function TpmsChassisWidget({
  fl,
  fr,
  rl,
  rr,
  unit,
  model,
  lang = 'zh',
  compact = false,
}: {
  fl: number | null | undefined;
  fr: number | null | undefined;
  rl: number | null | undefined;
  rr: number | null | undefined;
  unit: 'bar' | 'psi';
  model?: string | null;
  exteriorColor?: string | null;
  lang?: Lang;
  compact?: boolean;
}) {
  const mKey = normalizeTeslaModel(model);
  const cFl = pressureHealth(fl);
  const cFr = pressureHealth(fr);
  const cRl = pressureHealth(rl);
  const cRr = pressureHealth(rr);

  const lFl = lang === 'zh' ? '左前' : 'FL';
  const lFr = lang === 'zh' ? '右前' : 'FR';
  const lRl = lang === 'zh' ? '左后' : 'RL';
  const lRr = lang === 'zh' ? '右后' : 'RR';

  return (
    <div class={`tm-tpms-widget ${compact ? 'is-compact' : ''}`}>
      <div class="tm-tpms-side">
        <TireReadout label={lFl} val={fl} unit={unit} health={cFl} align="right" />
        <TireReadout label={lRl} val={rl} unit={unit} health={cRl} align="right" />
      </div>

      <svg
        class="tm-tpms-chassis"
        width={compact ? 54 : 68}
        height={compact ? 90 : 114}
        viewBox="0 0 120 200"
        fill="none"
        xmlns="http://www.w3.org/2000/svg"
        style={{ color: 'var(--bulma-text-strong, #0f172a)' }}
        aria-label={mKey === 'CT' ? 'Cybertruck TPMS' : `Model ${mKey} TPMS`}
      >
        <path
          d="M23 42H16C14.3431 42 13 43.3431 13 45V71C13 72.6569 14.3431 74 16 74H23C24.6569 74 26 72.6569 26 71V45C26 43.3431 24.6569 42 23 42Z"
          fill={cFl.stroke}
          fill-opacity="0.22"
          stroke={cFl.stroke}
          stroke-width="2.2"
        />
        <path
          d="M104 42H97C95.3431 42 94 43.3431 94 45V71C94 72.6569 95.3431 74 97 74H104C105.657 74 107 72.6569 107 71V45C107 43.3431 105.657 42 104 42Z"
          fill={cFr.stroke}
          fill-opacity="0.22"
          stroke={cFr.stroke}
          stroke-width="2.2"
        />
        <path
          d="M23 132H16C14.3431 132 13 133.343 13 135V161C13 162.657 14.3431 164 16 164H23C24.6569 164 26 162.657 26 161V135C26 133.343 24.6569 132 23 132Z"
          fill={cRl.stroke}
          fill-opacity="0.22"
          stroke={cRl.stroke}
          stroke-width="2.2"
        />
        <path
          d="M104 132H97C95.3431 132 94 133.343 94 135V161C94 162.657 95.3431 164 97 164H104C105.657 164 107 162.657 107 161V135C107 133.343 105.657 132 104 132Z"
          fill={cRr.stroke}
          fill-opacity="0.22"
          stroke={cRr.stroke}
          stroke-width="2.2"
        />
        <path d="M24 54L15 58L17 62L24 60Z M96 54L105 58L103 62L96 60Z" fill="currentColor" fill-opacity="0.32" />

        {mKey === 'CT' ? (
          <>
            <path
              d="M28 16L60 8L92 16L96 36V178L90 190H30L24 178V36Z"
              fill="currentColor"
              fill-opacity="0.06"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linejoin="round"
            />
            <path d="M33 48L60 40L87 48L85 110H35Z" fill="currentColor" fill-opacity="0.16" />
            <path d="M35 122H85M35 138H85M35 154H85M35 170H85" stroke="currentColor" stroke-opacity="0.35" stroke-width="1.3" stroke-linecap="round" />
          </>
        ) : mKey === 'X' ? (
          <>
            <path
              d="M42 11C31 12 24 20 23 33V156C23 171 27 183 37 187C48 190 72 190 83 187C93 183 97 171 97 156V33C96 20 89 12 78 11C66 9.5 54 9.5 42 11Z"
              fill="currentColor"
              fill-opacity="0.06"
              stroke="currentColor"
              stroke-width="1.9"
            />
            <path d="M35 55C50 51 70 51 85 55L87 82H33Z" fill="currentColor" fill-opacity="0.16" />
            <path d="M34 89H56V143H35Z M64 89H86L85 143H64Z" fill="currentColor" fill-opacity="0.14" />
          </>
        ) : mKey === 'S' ? (
          <>
            <path
              d="M45 10C34 11 27 19 25 32C24 46 25 65 25 82V152C25 168 29 180 38 185C48 189 72 189 82 185C91 180 95 168 95 152V82C95 65 96 46 95 32C93 19 86 11 75 10C65 9 55 9 45 10Z"
              fill="currentColor"
              fill-opacity="0.06"
              stroke="currentColor"
              stroke-width="1.9"
            />
            <path d="M38 64C52 60 68 60 82 64L84 88L81 144C67 149 53 149 39 144L36 88Z" fill="currentColor" fill-opacity="0.16" />
            <path d="M41 149H79L75 169H45Z" fill="currentColor" fill-opacity="0.12" />
            <path d="M36 42C51 39 69 39 84 42" stroke="currentColor" stroke-opacity="0.35" stroke-width="1.3" stroke-linecap="round" />
          </>
        ) : mKey === '3' ? (
          <>
            <path
              d="M45 13C34 14 28 21 26 34V153C26 168 30 179 39 183C49 187 71 187 81 183C90 179 94 168 94 153V34C92 21 86 14 75 13C65 11.5 55 11.5 45 13Z"
              fill="currentColor"
              fill-opacity="0.06"
              stroke="currentColor"
              stroke-width="1.9"
            />
            <path d="M37 59C52 55 68 55 83 59L85 86H35Z" fill="currentColor" fill-opacity="0.16" />
            <path d="M36 93H84L81 144C67 148 53 148 39 144Z" fill="currentColor" fill-opacity="0.14" />
          </>
        ) : (
          <>
            <path
              d="M44 12C33 13 26 21 24 34C23 48 24 67 24 83V153C24 169 28 181 37 185C47 189 73 189 83 185C92 181 96 169 96 153V83C96 67 97 48 96 34C94 21 87 13 76 12C66 10.5 54 10.5 44 12Z"
              fill="currentColor"
              fill-opacity="0.06"
              stroke="currentColor"
              stroke-width="1.9"
            />
            <path d="M36 56C51 51 69 51 84 56L87 86L84 144C69 150 51 150 36 144L33 86Z" fill="currentColor" fill-opacity="0.16" />
            <path d="M36 39C51 35.5 69 35.5 84 39" stroke="currentColor" stroke-opacity="0.35" stroke-width="1.3" stroke-linecap="round" />
            <path d="M38 164C52 167 68 167 82 164" stroke="currentColor" stroke-opacity="0.35" stroke-width="1.3" stroke-linecap="round" />
          </>
        )}
      </svg>

      <div class="tm-tpms-side">
        <TireReadout label={lFr} val={fr} unit={unit} health={cFr} align="left" />
        <TireReadout label={lRr} val={rr} unit={unit} health={cRr} align="left" />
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
  | 'tire'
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

const NAV_ICON_PATHS: Record<NavIconName, string> = {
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
  tire: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm0 6a4 4 0 1 0 0 8 4 4 0 0 0 0-8Zm0-6v6m0 8v6M2 12h6m8 0h6',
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

export function NavIcon({ name, size = 16 }: { name: NavIconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="1.8"
      stroke-linecap="round"
      stroke-linejoin="round"
      style={{ display: 'block', flexShrink: 0 }}
      aria-hidden="true"
    >
      <path d={NAV_ICON_PATHS[name] || NAV_ICON_PATHS.overview} />
    </svg>
  );
}
