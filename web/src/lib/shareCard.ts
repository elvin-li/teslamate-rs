export interface ShareCardStat {
  label: string;
  value: string;
  accent?: boolean;
}

export interface ShareCardData {
  eyebrow: string;
  title: string;
  subtitle?: string;
  badge?: string;
  stats: ShareCardStat[];
  /** Optional polyline segments of [lat, lon] rendered as a stylized route silhouette */
  routeSegments?: [number, number][][];
  /** Optional bar chart data (e.g., 12-month or daily distances) */
  bars?: { label: string; value: number }[];
  footerLeft?: string;
  footerRight?: string;
}

function getThemePalette(): {
  bg1: string;
  bg2: string;
  card: string;
  border: string;
  text: string;
  muted: string;
  accent: string;
  accentSoft: string;
} {
  const isDark =
    typeof document !== 'undefined' &&
    document.documentElement.getAttribute('data-theme') !== 'light';
  const style =
    (typeof document !== 'undefined' &&
      document.documentElement.getAttribute('data-style-theme')) ||
    'default';

  const accents: Record<string, [string, string]> = {
    default: ['#5b9bff', '#1e4ed8'],
    graphite: ['#e5e5ea', '#27272a'],
    ocean: ['#56b4e9', '#0b6ea8'],
    forest: ['#4fd1a5', '#16805c'],
    sunset: ['#f09474', '#c85a3b'],
    lavender: ['#a78bfa', '#6344d4'],
  };
  const [darkAcc, lightAcc] = accents[style] || accents.default;
  const accent = isDark ? darkAcc : lightAcc;

  if (isDark) {
    return {
      bg1: '#0b0e14',
      bg2: '#151b26',
      card: 'rgba(255,255,255,0.05)',
      border: 'rgba(255,255,255,0.12)',
      text: '#f4f6fa',
      muted: '#9ca3af',
      accent,
      accentSoft: `${accent}33`,
    };
  }
  return {
    bg1: '#f7f8fb',
    bg2: '#e9eef6',
    card: 'rgba(255,255,255,0.88)',
    border: 'rgba(15,23,42,0.10)',
    text: '#111827',
    muted: '#64748b',
    accent,
    accentSoft: `${accent}22`,
  };
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}

export function renderShareCardCanvas(data: ShareCardData): HTMLCanvasElement {
  const W = 1080;
  const H = 1620;
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext('2d');
  if (!ctx) return canvas;

  const p = getThemePalette();

  // Background gradient
  const grad = ctx.createLinearGradient(0, 0, W, H);
  grad.addColorStop(0, p.bg1);
  grad.addColorStop(1, p.bg2);
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, W, H);

  // Subtle decorative glow
  const glow = ctx.createRadialGradient(W * 0.82, H * 0.14, 40, W * 0.82, H * 0.14, 480);
  glow.addColorStop(0, p.accentSoft);
  glow.addColorStop(1, 'transparent');
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, W, H);

  const PAD = 72;
  let y = 96;

  // Eyebrow + optional badge
  ctx.fillStyle = p.accent;
  ctx.font = '700 28px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
  ctx.fillText(data.eyebrow.toUpperCase(), PAD, y);
  if (data.badge) {
    ctx.font = '600 26px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
    const bw = ctx.measureText(data.badge).width + 40;
    drawRoundedRect(ctx, W - PAD - bw, y - 36, bw, 50, 25);
    ctx.fillStyle = p.accentSoft;
    ctx.fill();
    ctx.strokeStyle = p.accent;
    ctx.lineWidth = 2;
    ctx.stroke();
    ctx.fillStyle = p.accent;
    ctx.fillText(data.badge, W - PAD - bw + 20, y - 2);
  }
  y += 82;

  // Title
  ctx.fillStyle = p.text;
  ctx.font = '800 66px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
  const titleLines = wrapText(ctx, data.title, W - PAD * 2);
  for (const line of titleLines.slice(0, 2)) {
    ctx.fillText(line, PAD, y);
    y += 78;
  }

  if (data.subtitle) {
    ctx.fillStyle = p.muted;
    ctx.font = '500 32px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
    ctx.fillText(data.subtitle.slice(0, 56), PAD, y + 6);
    y += 62;
  } else {
    y += 24;
  }

  // Visual block: route silhouette or mini bar chart
  const hasRoute = data.routeSegments && data.routeSegments.some((s) => s.length >= 2);
  const hasBars = data.bars && data.bars.some((b) => b.value > 0);
  if (hasRoute || hasBars) {
    const boxY = y + 18;
    const boxH = 470;
    const boxW = W - PAD * 2;
    drawRoundedRect(ctx, PAD, boxY, boxW, boxH, 32);
    ctx.fillStyle = p.card;
    ctx.fill();
    ctx.strokeStyle = p.border;
    ctx.lineWidth = 2;
    ctx.stroke();

    if (hasRoute && data.routeSegments) {
      drawRouteSilhouette(ctx, data.routeSegments, PAD + 48, boxY + 48, boxW - 96, boxH - 96, p.accent);
    } else if (hasBars && data.bars) {
      drawMiniBars(ctx, data.bars, PAD + 44, boxY + 48, boxW - 88, boxH - 110, p.accent, p.muted);
    }
    y = boxY + boxH + 44;
  } else {
    y += 28;
  }

  // Stats 2-column grid
  const cols = 2;
  const gap = 28;
  const cellW = (W - PAD * 2 - gap) / cols;
  const cellH = 176;
  const stats = data.stats.slice(0, 6);
  stats.forEach((st, i) => {
    const col = i % cols;
    const row = Math.floor(i / cols);
    const x = PAD + col * (cellW + gap);
    const cy = y + row * (cellH + gap);

    drawRoundedRect(ctx, x, cy, cellW, cellH, 26);
    ctx.fillStyle = p.card;
    ctx.fill();
    ctx.strokeStyle = st.accent ? p.accent : p.border;
    ctx.lineWidth = st.accent ? 2.5 : 1.5;
    ctx.stroke();

    ctx.fillStyle = p.muted;
    ctx.font = '600 25px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
    ctx.fillText(st.label, x + 32, cy + 56);

    ctx.fillStyle = st.accent ? p.accent : p.text;
    ctx.font = '800 54px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
    const val = st.value.length > 14 ? `${st.value.slice(0, 13)}…` : st.value;
    ctx.fillText(val, x + 32, cy + 128);
  });

  // Footer watermark
  const fy = H - 72;
  ctx.strokeStyle = p.border;
  ctx.lineWidth = 1.5;
  ctx.beginPath();
  ctx.moveTo(PAD, fy - 42);
  ctx.lineTo(W - PAD, fy - 42);
  ctx.stroke();

  ctx.fillStyle = p.text;
  ctx.font = '700 28px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
  ctx.fillText(data.footerLeft || 'TeslaMate-RS', PAD, fy);

  ctx.fillStyle = p.muted;
  ctx.font = '500 24px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
  const right = data.footerRight || new Date().toISOString().slice(0, 10);
  const rw = ctx.measureText(right).width;
  ctx.fillText(right, W - PAD - rw, fy);

  return canvas;
}

function wrapText(ctx: CanvasRenderingContext2D, text: string, maxW: number): string[] {
  const words = text.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [text];
  const lines: string[] = [];
  let cur = '';
  const pushOversizedToken = (token: string) => {
    for (const ch of Array.from(token)) {
      const next = cur + ch;
      if (cur && ctx.measureText(next).width > maxW) {
        lines.push(cur);
        cur = ch;
      } else {
        cur = next;
      }
    }
  };
  for (const w of words) {
    const cand = cur ? `${cur} ${w}` : w;
    if (ctx.measureText(cand).width <= maxW) {
      cur = cand;
    } else if (ctx.measureText(w).width > maxW) {
      if (cur) {
        lines.push(cur);
        cur = '';
      }
      pushOversizedToken(w);
    } else {
      if (cur) lines.push(cur);
      cur = w;
    }
  }
  if (cur) lines.push(cur);
  return lines.length > 0 ? lines : [text];
}

function drawRouteSilhouette(
  ctx: CanvasRenderingContext2D,
  segments: [number, number][][],
  x: number,
  y: number,
  w: number,
  h: number,
  accent: string
) {
  let minLat = Infinity;
  let maxLat = -Infinity;
  let minLon = Infinity;
  let maxLon = -Infinity;
  for (const seg of segments) {
    for (const [lat, lon] of seg) {
      if (!Number.isFinite(lat) || !Number.isFinite(lon)) continue;
      if (lat < minLat) minLat = lat;
      if (lat > maxLat) maxLat = lat;
      if (lon < minLon) minLon = lon;
      if (lon > maxLon) maxLon = lon;
    }
  }
  if (!Number.isFinite(minLat)) return;
  const latSpan = Math.max(maxLat - minLat, 0.002);
  const cosLat = Math.cos(((minLat + maxLat) / 2) * (Math.PI / 180));
  const lonSpan = Math.max((maxLon - minLon) * cosLat, 0.002);
  const scale = Math.min(w / lonSpan, h / latSpan);
  const drawW = lonSpan * scale;
  const drawH = latSpan * scale;
  const ox = x + (w - drawW) / 2;
  const oy = y + (h - drawH) / 2;

  const project = (lat: number, lon: number): [number, number] => [
    ox + (lon - minLon) * cosLat * scale,
    oy + (maxLat - lat) * scale,
  ];

  ctx.save();
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';
  ctx.strokeStyle = accent;
  ctx.lineWidth = 10;
  ctx.shadowColor = accent;
  ctx.shadowBlur = 18;
  for (const seg of segments) {
    if (seg.length < 2) continue;
    ctx.beginPath();
    seg.forEach(([lat, lon], idx) => {
      const [px, py] = project(lat, lon);
      if (idx === 0) ctx.moveTo(px, py);
      else ctx.lineTo(px, py);
    });
    ctx.stroke();
  }
  ctx.shadowBlur = 0;
  const firstSeg = segments.find((s) => s.length > 0);
  const lastSeg = [...segments].reverse().find((s) => s.length > 0);
  if (firstSeg) {
    const [sx, sy] = project(firstSeg[0][0], firstSeg[0][1]);
    ctx.fillStyle = '#22c55e';
    ctx.beginPath();
    ctx.arc(sx, sy, 12, 0, Math.PI * 2);
    ctx.fill();
  }
  if (lastSeg) {
    const lp = lastSeg[lastSeg.length - 1];
    const [ex, ey] = project(lp[0], lp[1]);
    ctx.fillStyle = '#ef4444';
    ctx.beginPath();
    ctx.arc(ex, ey, 12, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.restore();
}

function drawMiniBars(
  ctx: CanvasRenderingContext2D,
  bars: { label: string; value: number }[],
  x: number,
  y: number,
  w: number,
  h: number,
  accent: string,
  muted: string
) {
  const maxVal = Math.max(...bars.map((b) => b.value), 1);
  const count = bars.length;
  const step = w / count;
  const bw = Math.max(8, step * 0.62);

  bars.forEach((b, idx) => {
    const bh = Math.max(4, (b.value / maxVal) * h);
    const bx = x + idx * step + (step - bw) / 2;
    const by = y + h - bh;
    drawRoundedRect(ctx, bx, by, bw, bh, Math.min(8, bw / 2));
    ctx.fillStyle = accent;
    ctx.globalAlpha = b.value > 0 ? 0.92 : 0.25;
    ctx.fill();
    ctx.globalAlpha = 1;

    if (count <= 16 || idx % 2 === 0) {
      ctx.fillStyle = muted;
      ctx.font = '600 20px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
      const lw = ctx.measureText(b.label).width;
      ctx.fillText(b.label, bx + (bw - lw) / 2, y + h + 34);
    }
  });
}
