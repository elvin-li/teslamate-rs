import { useEffect, useMemo, useState } from 'preact/hooks';
import type { TimeRangeQuery } from '../../lib/api';
import {
  applyValueMappings,
  formatGrafanaValue,
  resolveGrafanaThresholdColor,
} from '../../lib/grafanaTransforms';
import { t, translateGrafanaLabel } from '../../lib/i18n';
import {
  GrafanaPanelBaseContext,
  PanelHeader,
  resolveColLabel,
  resolveDataLinkUrl,
  trimTrailingComma,
} from './utils';

interface TablePanelProps {
  ctx: GrafanaPanelBaseContext;
  onOpenDrive?: (id: number) => void;
  onOpenCharge?: (id: number) => void;
  onOpenDashboard?: (
    uid: string,
    opts?: { vars?: Record<string, string>; timeRange?: TimeRangeQuery }
  ) => void;
  onOpenGeofenceLink?: (href: string) => void;
}

const PAGE_SIZE = 100;

export function TablePanel({
  ctx,
  onOpenDrive,
  onOpenCharge,
  onOpenDashboard,
  onOpenGeofenceLink,
}: TablePanelProps) {
  const {
    panel,
    title,
    table,
    colConfigs,
    settings,
    vars,
    timeRangeMs,
    dashUid,
    lang,
    panelCls,
    gridStyle,
    infoOpen,
    popoverAlignLeft,
    onToggleInfo,
  } = ctx;

  const [sortCol, setSortCol] = useState<number | null>(null);
  const [sortAsc, setSortAsc] = useState(false);
  const [tablePage, setTablePage] = useState(0);

  useEffect(() => {
    setTablePage(0);
  }, [dashUid, table.rows, sortCol, sortAsc]);

  const visibleCols = useMemo(
    () =>
      table.columns
        .map((c, idx) => ({ c, idx, fc: colConfigs[idx] }))
        .filter(({ fc }) => !fc.hidden),
    [table.columns, colConfigs]
  );

  const displayRows = useMemo(() => {
    if (sortCol == null || sortCol >= table.columns.length) return table.rows;
    return [...table.rows].sort((a, b) => {
      const va = a[sortCol];
      const vb = b[sortCol];
      if (va == null && vb == null) return 0;
      if (va == null) return 1;
      if (vb == null) return -1;
      const cmp =
        typeof va === 'number' && typeof vb === 'number'
          ? va - vb
          : String(va).localeCompare(String(vb));
      return sortAsc ? cmp : -cmp;
    });
  }, [table.columns.length, table.rows, sortCol, sortAsc]);

  const totalPages = Math.max(1, Math.ceil(displayRows.length / PAGE_SIZE));
  const safePage = Math.min(tablePage, totalPages - 1);
  const pageRows = displayRows.slice(safePage * PAGE_SIZE, (safePage + 1) * PAGE_SIZE);

  const driveIdCol = table.columns.findIndex((c) => {
    const n = c.name.toLowerCase();
    return n === 'drive_id' || n === 'drive id' || (dashUid === 'Y8upc6ZRk' && n === 'id');
  });
  const chargeIdCol = table.columns.findIndex((c) => {
    const n = c.name.toLowerCase();
    return (
      n === 'charging_process_id' ||
      n === 'charging process id' ||
      (dashUid === 'TSmNYvRRk' && n === 'id') ||
      (dashUid === 'FkUpJpQZk' && panel.id === 36 && n === 'id')
    );
  });
  const hasActionCol = driveIdCol >= 0 || chargeIdCol >= 0;

  function handleDataLinkClick(e: Event, href: string, row: any[]) {
    e.preventDefault();
    if (href.includes('geo-fences')) {
      onOpenGeofenceLink?.(href);
      return;
    }
    const dashMatch = /(?:^|\/)d\/([a-zA-Z0-9_-]+)/.exec(href);
    if (dashMatch && onOpenDashboard) {
      const [, qs] = href.split('?');
      const params = new URLSearchParams(qs || '');
      const parsedVars: Record<string, string> = {};
      params.forEach((v, k) => {
        if (k.startsWith('var-')) {
          parsedVars[k.slice(4)] = v;
        }
      });
      const fromParam = params.get('from');
      const toParam = params.get('to');
      const tr: TimeRangeQuery | undefined =
        fromParam || toParam
          ? { from: fromParam || undefined, to: toParam || undefined, nonce: Date.now() }
          : undefined;
      onOpenDashboard(dashMatch[1], {
        vars: Object.keys(parsedVars).length ? parsedVars : undefined,
        timeRange: tr,
      });
      return;
    }
    const did = driveIdCol >= 0 ? Number(row[driveIdCol]) : NaN;
    if (href.includes('drive') && Number.isFinite(did) && did > 0 && onOpenDrive) {
      onOpenDrive(did);
      return;
    }
    const chid = chargeIdCol >= 0 ? Number(row[chargeIdCol]) : NaN;
    if (href.includes('charge') && Number.isFinite(chid) && chid > 0 && onOpenCharge) {
      onOpenCharge(chid);
      return;
    }
    window.open(href, '_blank', 'noopener,noreferrer');
  }

  return (
    <div class={panelCls} style={gridStyle}>
      <PanelHeader
        title={title}
        description={panel.description}
        timeFrom={panel.time_from}
        lang={lang}
        infoOpen={infoOpen}
        alignLeft={popoverAlignLeft}
        onToggleInfo={onToggleInfo}
        warning={ctx.partialError}
        warningRefs={ctx.partialRefs}
      />
      <div class="gf-table-wrap" tabIndex={0}>
        <table class="table is-narrow is-striped is-hoverable is-fullwidth is-size-7 tm-resp-table">
          <thead>
            <tr>
              {visibleCols.map(({ c, idx, fc }) => {
                const headerLabel = resolveColLabel(fc, c.name, lang);
                const isSorted = sortCol === idx;
                return (
                  <th
                    key={c.name}
                    aria-sort={isSorted ? (sortAsc ? 'ascending' : 'descending') : 'none'}
                    class={isSorted ? 'is-sorted' : 'is-sortable'}
                    style={{
                      cursor: 'pointer',
                      whiteSpace: 'nowrap',
                      textAlign: (fc.align as any) || undefined,
                      ...(fc.minWidth ? { minWidth: `${fc.minWidth}px` } : {}),
                    }}
                    onClick={() => {
                      if (sortCol === idx) setSortAsc((a) => !a);
                      else {
                        setSortCol(idx);
                        setSortAsc(false);
                      }
                    }}
                  >
                    <span class="gf-th-inner">
                      <span>{headerLabel}</span>
                      <span class="gf-sort-ind" aria-hidden="true">
                        {isSorted ? (sortAsc ? '▲' : '▼') : '⇅'}
                      </span>
                    </span>
                  </th>
                );
              })}
              {hasActionCol && <th />}
            </tr>
          </thead>
          <tbody>
            {pageRows.length === 0 && (
              <tr>
                <td colSpan={visibleCols.length + (hasActionCol ? 1 : 0)} class="has-text-centered has-text-grey py-4">
                  {t(lang, 'common.no_rows')}
                </td>
              </tr>
            )}
            {pageRows.map((row, rIdx) => {
              const did = driveIdCol >= 0 ? Number(row[driveIdCol]) : null;
              const chid = chargeIdCol >= 0 ? Number(row[chargeIdCol]) : null;
              return (
                <tr key={safePage * PAGE_SIZE + rIdx}>
                  {visibleCols.map(({ c, idx, fc }) => {
                    const cell = row[idx];
                    const inferredUnit =
                      fc.unit ||
                      (c.kind === 'time' ||
                      (typeof cell === 'number' && c.name.endsWith('_ts') && cell > 1_000_000_000_000)
                        ? 'dateTimeAsLocal'
                        : undefined);
                    const mapped = applyValueMappings(cell, fc.mappings);
                    const rawText =
                      mapped?.color === 'transparent' && mapped.text === ''
                        ? ''
                        : formatGrafanaValue(cell, inferredUnit, fc.decimals, settings, fc.mappings, lang);
                    const text = trimTrailingComma(translateGrafanaLabel(lang, rawText));
                    const textColor =
                      mapped?.color && mapped.color !== 'transparent'
                        ? mapped.color
                        : fc.cellColorText
                        ? resolveGrafanaThresholdColor(cell, fc.thresholds)
                        : undefined;
                    const label = resolveColLabel(fc, c.name, lang);
                    const linkDef = fc.links?.[0];
                    const linkHref = linkDef?.url
                      ? resolveDataLinkUrl(
                          String(linkDef.url),
                          row,
                          table.columns,
                          cell,
                          vars,
                          dashUid,
                          timeRangeMs
                        )
                      : null;

                    let gaugePct: number | null = null;
                    if (fc.cellGaugeMode && typeof cell === 'number' && Number.isFinite(cell)) {
                      const gmin = fc.min ?? 0;
                      const gmax = fc.max ?? 100;
                      if (gmax > gmin) {
                        gaugePct = Math.max(0, Math.min(100, ((cell - gmin) / (gmax - gmin)) * 100));
                      }
                    }

                    return (
                      <td
                        key={c.name}
                        data-label={label || undefined}
                        class="is-tabular"
                        style={{
                          textAlign: (fc.align as any) || undefined,
                          whiteSpace: text && text.length <= 22 ? 'nowrap' : undefined,
                          ...(textColor ? { color: textColor, fontWeight: 600 } : {}),
                        }}
                      >
                        {gaugePct !== null ? (
                          <div class="gf-cell-gauge">
                            <div class="gf-cell-gauge-track">
                              <div
                                class="gf-cell-gauge-fill"
                                style={{
                                  width: `${gaugePct.toFixed(1)}%`,
                                  backgroundColor:
                                    resolveGrafanaThresholdColor(cell, fc.thresholds) || ctx.theme.accent,
                                }}
                              />
                            </div>
                            <span>{text}</span>
                          </div>
                        ) : linkHref ? (
                          <a
                            href={linkHref}
                            class="has-text-link"
                            title={linkDef?.title ? translateGrafanaLabel(lang, linkDef.title) : text}
                            onClick={(e) => handleDataLinkClick(e, linkHref, row)}
                          >
                            {text || t(lang, 'common.detail')}
                          </a>
                        ) : text && text.length > 36 ? (
                          <span class="gf-cell-clip" title={text}>
                            {text}
                          </span>
                        ) : (
                          text
                        )}
                      </td>
                    );
                  })}
                  {hasActionCol && (
                    <td style={{ whiteSpace: 'nowrap' }}>
                      {did != null && Number.isFinite(did) && did > 0 && onOpenDrive && (
                        <button
                          type="button"
                          class="button is-small is-link is-light"
                          onClick={() => onOpenDrive(did)}
                        >
                          {t(lang, 'common.detail')}
                        </button>
                      )}
                      {chid != null && Number.isFinite(chid) && chid > 0 && onOpenCharge && (
                        <button
                          type="button"
                          class="button is-small is-success is-light ml-1"
                          onClick={() => onOpenCharge(chid)}
                        >
                          {t(lang, 'common.detail')}
                        </button>
                      )}
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {displayRows.length > PAGE_SIZE && (
        <div class="gf-table-pager is-size-7">
          <span class="has-text-grey is-tabular">
            {t(lang, 'dm.page_of', { p: safePage + 1, total: totalPages, n: displayRows.length })}
          </span>
          <div class="buttons are-small mb-0">
            <button
              type="button"
              class="button is-small mb-0"
              disabled={safePage === 0}
              onClick={() => setTablePage((p) => Math.max(0, p - 1))}
            >
              {t(lang, 'dm.prev_page')}
            </button>
            <button
              type="button"
              class="button is-small mb-0"
              disabled={safePage >= totalPages - 1}
              onClick={() => setTablePage((p) => Math.min(totalPages - 1, p + 1))}
            >
              {t(lang, 'dm.next_page')}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
