import type { ComponentType } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import {
  BackupsStatusResponse,
  BackupVerifyResult,
  CarInfo,
  dataApi,
  FeaturePrefs,
  GlobalSettings,
  MaintenanceReport,
} from '../lib/api';
import { Lang, t } from '../lib/i18n';

interface Props {
  carId: number;
  cars: CarInfo[];
  settings?: GlobalSettings;
  prefs?: FeaturePrefs;
  lang?: Lang;
  onCarsChanged?: () => void;
  onOpenDrive?: (driveId: number) => void;
}

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function fmtUnix(sec: number): string {
  if (!sec) return '—';
  const d = new Date(sec * 1000);
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function DataManagementView({ carId, cars, settings, prefs, lang = 'en', onCarsChanged, onOpenDrive }: Props) {
  const [backups, setBackups] = useState<BackupsStatusResponse | null>(null);
  const [report, setReport] = useState<MaintenanceReport | null>(null);
  const [verifyMap, setVerifyMap] = useState<Record<string, BackupVerifyResult>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [journeysOpen, setJourneysOpen] = useState(false);
  const [JourneysComp, setJourneysComp] = useState<ComponentType<any> | null>(null);
  const [selectedShort, setSelectedShort] = useState<number[]>([]);
  const [srcCar, setSrcCar] = useState<number>(cars[0]?.car.id ?? carId);
  const [dstCar, setDstCar] = useState<number>(cars[1]?.car.id ?? carId);
  const [deleteSourceCar, setDeleteSourceCar] = useState(true);
  const [mergePage, setMergePage] = useState(0);
  const [shortPage, setShortPage] = useState(0);
  const [confirmText, setConfirmText] = useState('');
  const [pendingAction, setPendingAction] = useState<{
    title: string;
    detail: string;
    requirePhrase?: string;
    run: () => Promise<void>;
  } | null>(null);
  const dlgRef = useRef<HTMLDialogElement>(null);
  const reqSeqRef = useRef(0);

  async function refreshAll() {
    const seq = ++reqSeqRef.current;
    const [b, r] = await Promise.all([
      dataApi.backups().catch(() => null),
      dataApi.maintenanceReport(carId).catch(() => null),
    ]);
    if (reqSeqRef.current !== seq) return;
    if (b) setBackups(b);
    if (r) {
      setReport(r);
      setSelectedShort([]);
    }
  }

  useEffect(() => {
    refreshAll();
  }, [carId]);

  useEffect(() => {
    if (!journeysOpen || JourneysComp) return;
    let alive = true;
    import('./dashboards/JourneysView').then((m) => {
      if (alive) setJourneysComp(() => m.JourneysView);
    });
    return () => {
      alive = false;
    };
  }, [journeysOpen, JourneysComp]);

  useEffect(() => {
    if (!backups?.running) return;
    const t = window.setInterval(() => {
      dataApi.backups().then(setBackups).catch(() => {});
    }, 2500);
    return () => clearInterval(t);
  }, [backups?.running]);

  function askConfirm(
    title: string,
    detail: string,
    run: () => Promise<void>,
    requirePhrase?: string
  ) {
    setConfirmText('');
    setPendingAction({ title, detail, requirePhrase, run });
    setTimeout(() => dlgRef.current?.showModal(), 0);
  }

  async function confirmExecute() {
    if (!pendingAction) return;
    const act = pendingAction;
    dlgRef.current?.close();
    setPendingAction(null);
    setBusy('modal');
    try {
      await act.run();
    } catch (e) {
      setNotice(
        lang === 'zh'
          ? `操作失败：${(e as Error).message}`
          : `Operation failed: ${(e as Error).message}`
      );
    } finally {
      setBusy(null);
    }
  }

  async function handleCreateBackup() {
    setBusy('backup');
    try {
      const res = await dataApi.createBackup();
      setBackups(res);
    } catch (e) {
      setNotice(`Backup start failed: ${(e as Error).message}`);
    } finally {
      setBusy(null);
    }
  }

  async function handleVerify(filename: string) {
    setBusy(`verify:${filename}`);
    try {
      const res = await dataApi.verifyBackup(filename);
      setVerifyMap((m) => ({ ...m, [filename]: res }));
      setNotice(
        res.ok
          ? lang === 'zh'
            ? `${filename} 校验通过（解压后 ${fmtBytes(res.uncompressed_bytes)}）`
            : `${filename} verified (${fmtBytes(res.uncompressed_bytes)} uncompressed)`
          : lang === 'zh'
          ? `${filename} 校验失败：${res.message}`
          : `${filename} verification failed: ${res.message}`
      );
    } catch (e) {
      setNotice(`Verify failed: ${(e as Error).message}`);
    } finally {
      setBusy(null);
    }
  }

  function toggleShort(id: number) {
    setSelectedShort((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]
    );
  }

  return (
    <div>
      {notice && (
        <div class="notification is-info is-light is-size-7 py-2">
          <button type="button" class="delete" onClick={() => setNotice(null)} />
          {notice}
        </div>
      )}

      {report && (
        <div class="box">
          <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
            <div>
              <h3 class="title is-6 mb-1">{t(lang, 'dm.health_title')}</h3>
              <p class="is-size-7 has-text-grey">
                DB: {fmtBytes(report.health.database_bytes)} · {lang === 'zh' ? '孤立行程' : 'Orphan drives'}: {report.health.orphan_drives_count} · {lang === 'zh' ? '孤立充电' : 'Orphan charges'}:{' '}
                {report.health.orphan_charges_count} · {lang === 'zh' ? '短幽灵行程' : 'Ghost short drives'}: {report.health.short_drives_count}
              </p>
            </div>
            <button type="button" onClick={refreshAll} class="button is-small">
              {t(lang, 'dm.refresh')}
            </button>
          </div>
          <div class="columns is-multiline is-mobile">
            {report.health.tables.slice(0, 4).map((t) => (
              <div key={t.table_name} class="column is-6-mobile is-3-tablet">
                <div class="box py-2 px-3 mb-0">
                  <div class="is-size-7 has-text-grey">{t.table_name}</div>
                  <div class="is-size-6 has-text-weight-semibold is-tabular">
                    {t.row_estimate.toLocaleString()} {lang === 'zh' ? '行' : 'rows'}
                  </div>
                  <div class="is-size-7 has-text-grey is-tabular">{fmtBytes(t.total_bytes)}</div>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      <div class="box">
        <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
          <div>
            <h3 class="title is-6 mb-1">{t(lang, 'dm.local_title')}</h3>
            <p class="is-size-7 has-text-grey">
              {backups?.enabled
                ? `${lang === 'zh' ? '目录' : 'Dir'}: ${backups.backup_dir} · ${
                    backups.schedule_hours > 0
                      ? `${backups.schedule_hours}h`
                      : lang === 'zh'
                      ? '仅手动'
                      : 'Manual only'
                  } · ${lang === 'zh' ? `保留 ${backups.retention_count} 份` : `Keep ${backups.retention_count}`}`
                : 'BACKUP_DIR not configured'}
            </p>
          </div>
          <button
            type="button"
            disabled={!backups?.enabled || !backups?.pg_dump_available || backups?.running || busy === 'backup'}
            onClick={handleCreateBackup}
            class={`button is-small is-success ${backups?.running ? 'is-loading' : ''}`}
          >
            {t(lang, 'dm.run_local')}
          </button>
        </div>

        {backups?.message && <div class="notification is-light is-size-7 py-2">{backups.message}</div>}

        <div class="gf-table-wrap" tabIndex={0}>
          <table class="table is-striped is-hoverable is-fullwidth is-narrow is-size-7 tm-resp-table">
            <thead>
              <tr>
                <th>{t(lang, 'dm.th_file')}</th>
                <th>{t(lang, 'cloud.th_raw')}</th>
                <th>{t(lang, 'dm.th_created')}</th>
                <th>{t(lang, 'dm.th_integrity')}</th>
                <th class="has-text-right">{t(lang, 'cloud.th_actions')}</th>
              </tr>
            </thead>
            <tbody>
              {(backups?.files || []).map((f) => {
                const v = verifyMap[f.filename];
                return (
                  <tr key={f.filename}>
                    <td data-label={t(lang, 'dm.th_file')} class="is-tabular">{f.filename}</td>
                    <td data-label={t(lang, 'cloud.th_raw')} class="is-tabular">{fmtBytes(f.size_bytes)}</td>
                    <td data-label={t(lang, 'dm.th_created')} class="is-tabular">{fmtUnix(f.modified_unix)}</td>
                    <td data-label={t(lang, 'dm.th_integrity')}>
                      {v ? (
                        <span class={`tag is-light ${v.ok ? 'is-success' : 'is-danger'}`}>
                          {v.ok ? `OK (${fmtBytes(v.uncompressed_bytes)})` : lang === 'zh' ? '校验失败' : 'Failed'}
                        </span>
                      ) : (
                        <span class="has-text-grey">{t(lang, 'dm.unverified')}</span>
                      )}
                    </td>
                    <td data-label={t(lang, 'cloud.th_actions')} class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                      <button
                        type="button"
                        disabled={busy === `verify:${f.filename}`}
                        onClick={() => handleVerify(f.filename)}
                        class="button is-small is-light mr-1"
                      >
                        {busy === `verify:${f.filename}` ? t(lang, 'dm.verifying') : t(lang, 'cloud.verify')}
                      </button>
                      <a
                        href={dataApi.backupDownloadUrl(f.filename)}
                        download={f.filename}
                        class="button is-small is-link is-light mr-1"
                      >
                        {t(lang, 'cloud.download')}
                      </a>
                      <button
                        type="button"
                        onClick={() =>
                          askConfirm(
                            lang === 'zh' ? '删除本地备份' : 'Delete Local Backup',
                            lang === 'zh' ? `确认永久删除 ${f.filename}？` : `Permanently delete ${f.filename}?`,
                            async () => {
                              const next = await dataApi.deleteBackup(f.filename);
                              setBackups(next);
                              setNotice(lang === 'zh' ? `已删除 ${f.filename}` : `Deleted ${f.filename}`);
                            }
                          )
                        }
                        class="button is-small is-danger is-light"
                      >
                        {t(lang, 'common.delete')}
                      </button>
                    </td>
                  </tr>
                );
              })}
              {(!backups || backups.files.length === 0) && (
                <tr>
                  <td colSpan={5} class="has-text-centered has-text-grey py-4">
                    {t(lang, 'dm.empty_local')}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      {report && (report.merge_drive_candidates.length > 0 || report.merge_charge_candidates.length > 0) && (() => {
        const mergeItems = [
          ...report.merge_drive_candidates.map((c) => ({ kind: 'drive' as const, c })),
          ...report.merge_charge_candidates.map((c) => ({ kind: 'charge' as const, c })),
        ];
        const pageSize = 10;
        const totalPages = Math.max(1, Math.ceil(mergeItems.length / pageSize));
        const safePage = Math.min(mergePage, totalPages - 1);
        const visibleMerges = mergeItems.slice(safePage * pageSize, (safePage + 1) * pageSize);
        return (
          <div class="box">
            <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
              <h3 class="title is-6 mb-0">{t(lang, 'dm.merge_title')} ({mergeItems.length})</h3>
              {totalPages > 1 && (
                <div class="is-flex is-align-items-center is-size-7" style={{ gap: '0.4rem' }}>
                  <button type="button" class="button is-small" disabled={safePage === 0} onClick={() => setMergePage((p) => Math.max(0, p - 1))}>{t(lang, 'dm.prev_page')}</button>
                  <span class="has-text-grey is-tabular">{t(lang, 'dm.page_of', { p: safePage + 1, total: totalPages, n: mergeItems.length })}</span>
                  <button type="button" class="button is-small" disabled={safePage >= totalPages - 1} onClick={() => setMergePage((p) => Math.min(totalPages - 1, p + 1))}>{t(lang, 'dm.next_page')}</button>
                </div>
              )}
            </div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: '0.5rem' }}>
              {visibleMerges.map((item) =>
                item.kind === 'drive' ? (
                  <div
                    key={`md-${item.c.first_id}-${item.c.second_id}`}
                    class="box py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center"
                    style={{ gap: '0.5rem' }}
                  >
                    <div class="is-size-7">
                      <strong class="has-text-link">
                        {lang === 'zh' ? `分段行程 #${item.c.first_id} + #${item.c.second_id}` : `Split Drives #${item.c.first_id} + #${item.c.second_id}`}
                      </strong>{' '}
                      <span class="has-text-grey">
                        ({lang === 'zh' ? '间隔' : 'gap'} {item.c.gap_min}m{item.c.gap_meters != null ? ` / ${item.c.gap_meters}m` : ''} · {item.c.combined_distance_km} km)
                      </span>
                      <div class="has-text-grey">
                        {item.c.first_start} → {item.c.second_end} ({item.c.start_address || '—'} → {item.c.end_address || '—'})
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        askConfirm(
                          lang === 'zh' ? '合并相邻行程' : 'Merge Adjacent Drives',
                          lang === 'zh'
                            ? `合并行程 #${item.c.first_id} 与 #${item.c.second_id} 并重算里程、能耗和海拔？`
                            : `Merge Drive #${item.c.first_id} and #${item.c.second_id} and recalculate distance, efficiency, and elevation?`,
                          async () => {
                            const res = await dataApi.mergeDrives([item.c.first_id, item.c.second_id]);
                            setNotice(
                              lang === 'zh'
                                ? `已合并至行程 #${res.kept_drive_id}（${res.distance_km?.toFixed(2) ?? '—'} km）`
                                : `Merged into Drive #${res.kept_drive_id} (${res.distance_km?.toFixed(2) ?? '—'} km)`
                            );
                            await refreshAll();
                          }
                        )
                      }
                      class="button is-small is-link"
                    >
                      {lang === 'zh' ? '合并行程' : 'Merge Drives'}
                    </button>
                  </div>
                ) : (
                  <div
                    key={`mc-${item.c.first_id}-${item.c.second_id}`}
                    class="box py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center"
                    style={{ gap: '0.5rem' }}
                  >
                    <div class="is-size-7">
                      <strong class="has-text-warning">
                        {lang === 'zh' ? `分段充电 #${item.c.first_id} + #${item.c.second_id}` : `Split Charges #${item.c.first_id} + #${item.c.second_id}`}
                      </strong>{' '}
                      <span class="has-text-grey">
                        ({lang === 'zh' ? '间隔' : 'gap'} {item.c.gap_min}m · {item.c.combined_energy_kwh} kWh · {item.c.location || '—'})
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        askConfirm(
                          lang === 'zh' ? '合并相邻充电' : 'Merge Adjacent Charges',
                          lang === 'zh'
                            ? `合并充电 #${item.c.first_id} 与 #${item.c.second_id} 并重算费用与效率？`
                            : `Merge Charge #${item.c.first_id} and #${item.c.second_id} and recalculate cost & efficiency?`,
                          async () => {
                            const res = await dataApi.mergeCharges([item.c.first_id, item.c.second_id]);
                            setNotice(
                              lang === 'zh'
                                ? `已合并至充电 #${res.kept_charge_id}（+${res.energy_added_kwh ?? '—'} kWh）`
                                : `Merged into Charge #${res.kept_charge_id} (+${res.energy_added_kwh ?? '—'} kWh)`
                            );
                            await refreshAll();
                          }
                        )
                      }
                      class="button is-small is-warning"
                    >
                      {lang === 'zh' ? '合并充电' : 'Merge Charges'}
                    </button>
                  </div>
                )
              )}
            </div>
          </div>
        );
      })()}

      {prefs?.journeys_enabled !== false && settings && (() => {
        const currentCar = cars.find((c) => c.car.id === carId) || cars[0];
        return (
          <div class="box">
            <button
              type="button"
              class="tm-collapsible-head"
              aria-expanded={journeysOpen}
              onClick={() => setJourneysOpen((v) => !v)}
            >
              <div>
                <h3 class="title is-6 mb-1">{t(lang, 'feat.journeys')}</h3>
                <p class="is-size-7 has-text-grey has-text-weight-normal">
                  {lang === 'zh'
                    ? '将多段连贯出行合并为一次完整旅程，聚合里程、耗时、途中充电与路线预览。'
                    : 'Combine multi-leg drives into single journeys with combined stats, charging, and route preview.'}
                </p>
              </div>
              <span class="is-size-7 has-text-grey">{journeysOpen ? '▾' : '▸'}</span>
            </button>
            {journeysOpen && (
              <div class="mt-3 pt-3" style={{ borderTop: '1px solid var(--tm-border)' }}>
                {!JourneysComp ? (
                  <div class="has-text-centered py-4 is-size-7 has-text-grey">{t(lang, 'common.loading')}</div>
                ) : (
                  <JourneysComp
                    embedded
                    carId={carId}
                    carName={currentCar?.car.name || currentCar?.car.vin || `#${carId}`}
                    settings={settings}
                    prefs={prefs}
                    lang={lang}
                    onOpenDrive={(did: number) => onOpenDrive?.(did)}
                  />
                )}
              </div>
            )}
          </div>
        );
      })()}

      {report && (report.orphan_drives.length > 0 || report.orphan_charges.length > 0) && (
        <div class="box">
          <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
            <div>
              <h3 class="title is-6 mb-1">{t(lang, 'dm.repair_title')}</h3>
              <p class="is-size-7 has-text-grey">{t(lang, 'dm.repair_sub')}</p>
            </div>
            <div class="buttons mb-0">
              {report.orphan_drives.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      lang === 'zh' ? '修复未闭合行程' : 'Repair Orphan Drives',
                      lang === 'zh'
                        ? `补全或清理 ${report.orphan_drives.length} 条未闭合行程记录？（${report.orphan_drives.slice(0, 10).map((d) => `#${d.id}`).join(', ')}${report.orphan_drives.length > 10 ? '…' : ''}）`
                        : `Close/clean ${report.orphan_drives.length} unclosed drive records? (${report.orphan_drives.slice(0, 10).map((d) => `#${d.id}`).join(', ')}${report.orphan_drives.length > 10 ? '…' : ''})`,
                      async () => {
                        const res = await dataApi.repairOrphanDrives(report.orphan_drives.map((d) => d.id));
                        const skipZh = res.skipped ? `，跳过 ${res.skipped} 条活跃记录` : '';
                        const skipEn = res.skipped ? `, ${res.skipped} active skipped` : '';
                        setNotice(
                          lang === 'zh'
                            ? `已修复行程：闭合 ${res.closed} 条，清理空壳 ${res.deleted} 条${skipZh}`
                            : `Repaired drives: ${res.closed} closed, ${res.deleted} empty removed${skipEn}`
                        );
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-link mb-0"
                >
                  {t(lang, 'dm.repair_drives_btn', { n: report.orphan_drives.length })}
                </button>
              )}
              {report.orphan_charges.length > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    askConfirm(
                      lang === 'zh' ? '修复未闭合充电' : 'Repair Orphan Charges',
                      lang === 'zh'
                        ? `补全或清理 ${report.orphan_charges.length} 条未闭合充电记录？（${report.orphan_charges.slice(0, 10).map((c) => `#${c.id}`).join(', ')}${report.orphan_charges.length > 10 ? '…' : ''}）`
                        : `Complete/clean ${report.orphan_charges.length} unclosed charge records? (${report.orphan_charges.slice(0, 10).map((c) => `#${c.id}`).join(', ')}${report.orphan_charges.length > 10 ? '…' : ''})`,
                      async () => {
                        const res = await dataApi.repairOrphanCharges(report.orphan_charges.map((c) => c.id));
                        const skipZh = res.skipped ? `，跳过 ${res.skipped} 条活跃记录` : '';
                        const skipEn = res.skipped ? `, ${res.skipped} active skipped` : '';
                        setNotice(
                          lang === 'zh'
                            ? `已修复充电：补全 ${res.completed} 条，清理空壳 ${res.deleted} 条${skipZh}`
                            : `Repaired charges: ${res.completed} completed, ${res.deleted} empty removed${skipEn}`
                        );
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-warning mb-0"
                >
                  {t(lang, 'dm.repair_charges_btn', { n: report.orphan_charges.length })}
                </button>
              )}
            </div>
          </div>
        </div>
      )}

      {report && report.short_drives.length > 0 && (() => {
        const sPageSize = 15;
        const sPages = Math.max(1, Math.ceil(report.short_drives.length / sPageSize));
        const sCur = Math.min(shortPage, sPages - 1);
        const visibleShort = report.short_drives.slice(sCur * sPageSize, (sCur + 1) * sPageSize);
        return (
          <div class="box">
            <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
              <div>
                <h3 class="title is-6 mb-1">{t(lang, 'dm.ghost_drives_title')} (&lt; 0.25 km / 0 min)</h3>
                <p class="is-size-7 has-text-grey">
                  {lang === 'zh' ? '仅清理空行程包裹记录，完整保留原始 GPS 采样点。' : 'Keeps raw GPS positions while removing empty drive wrappers.'}
                </p>
              </div>
              <div class="buttons mb-0">
                <button
                  type="button"
                  class="button is-small mb-0"
                  onClick={() =>
                    setSelectedShort(
                      selectedShort.length === report.short_drives.length
                        ? []
                        : report.short_drives.map((d) => d.id)
                    )
                  }
                >
                  {selectedShort.length === report.short_drives.length
                    ? (lang === 'zh' ? '取消全选' : 'Clear Selection')
                    : (lang === 'zh' ? '全选' : 'Select All')}
                </button>
                <button
                  type="button"
                  disabled={selectedShort.length === 0}
                  onClick={() =>
                    askConfirm(
                      lang === 'zh' ? '删除极短行程' : 'Delete Short Drives',
                      lang === 'zh'
                        ? `确认删除选中的 ${selectedShort.length} 条极短行程记录？（原始 GPS 点仍保留）`
                        : `Delete ${selectedShort.length} short drive records? (Raw positions remain intact.)`,
                      async () => {
                        const res = await dataApi.deleteDrives(selectedShort);
                        setNotice(
                          lang === 'zh'
                            ? `已清理 ${res.deleted} 条极短行程`
                            : `Removed ${res.deleted} short drives`
                        );
                        await refreshAll();
                      }
                    )
                  }
                  class="button is-small is-danger mb-0"
                >
                  {lang === 'zh' ? `删除选中 (${selectedShort.length})` : `Delete Selected (${selectedShort.length})`}
                </button>
              </div>
            </div>
            <div>
              {visibleShort.map((d) => (
                <label key={d.id} class="is-flex is-justify-content-space-between is-align-items-center py-1 px-2 is-size-7" style={{ cursor: 'pointer' }}>
                  <span class="is-inline-flex is-align-items-center" style={{ gap: '0.4rem' }}>
                    <input
                      type="checkbox"
                      checked={selectedShort.includes(d.id)}
                      onChange={() => toggleShort(d.id)}
                    />
                    #{d.id} · {d.start_date} · <span class="has-text-grey">{d.start_address || '—'}</span>
                  </span>
                  <span class="is-tabular has-text-grey">
                    {(d.distance_km ?? 0).toFixed(2)} km · {d.duration_min ?? 0}m
                  </span>
                </label>
              ))}
            </div>
            {sPages > 1 && (
              <div class="is-flex is-justify-content-flex-end is-align-items-center is-size-7 mt-2" style={{ gap: '0.4rem' }}>
                <button type="button" class="button is-small" disabled={sCur === 0} onClick={() => setShortPage((p) => Math.max(0, p - 1))}>{t(lang, 'dm.prev_page')}</button>
                <span class="has-text-grey is-tabular">{t(lang, 'dm.page_of', { p: sCur + 1, total: sPages, n: report.short_drives.length })}</span>
                <button type="button" class="button is-small" disabled={sCur >= sPages - 1} onClick={() => setShortPage((p) => Math.min(sPages - 1, p + 1))}>{t(lang, 'dm.next_page')}</button>
              </div>
            )}
          </div>
        );
      })()}

      {cars.length > 1 && (
        <details class="box">
          <summary class="has-text-weight-semibold is-size-6" style={{ cursor: 'pointer' }}>
            {t(lang, 'dm.cross_merge')}
          </summary>
          <div class="is-flex is-flex-wrap-wrap is-align-items-flex-end mt-3" style={{ gap: '0.75rem' }}>
            <div class="field mb-0">
              <label class="label is-small">{t(lang, 'dm.src_car')}</label>
              <div class="select is-small">
                <select value={srcCar} onChange={(e) => setSrcCar(Number(e.currentTarget.value))}>
                  {cars.map((c) => (
                    <option key={c.car.id} value={c.car.id}>
                      #{c.car.id} {c.car.name || c.car.vin}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <div class="field mb-0">
              <label class="label is-small">{t(lang, 'dm.dst_car')}</label>
              <div class="select is-small">
                <select value={dstCar} onChange={(e) => setDstCar(Number(e.currentTarget.value))}>
                  {cars.map((c) => (
                    <option key={c.car.id} value={c.car.id}>
                      #{c.car.id} {c.car.name || c.car.vin}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <label class="checkbox is-size-7" style={{ minHeight: '30px' }}>
              <input
                type="checkbox"
                checked={deleteSourceCar}
                onChange={(e) => setDeleteSourceCar(e.currentTarget.checked)}
              />
              {t(lang, 'dm.del_src_car')}
            </label>
            <button
              type="button"
              disabled={srcCar === dstCar}
              onClick={() =>
                askConfirm(
                  t(lang, 'dm.cross_merge'),
                  lang === 'zh'
                    ? `确认将车辆 #${srcCar} 的全部行程、充电、轨迹与状态记录迁移到车辆 #${dstCar}？`
                    : `Move all drives, charges, positions, states and updates from Car #${srcCar} to Car #${dstCar}?`,
                  async () => {
                    const res = await dataApi.mergeCars(srcCar, dstCar, deleteSourceCar);
                    setNotice(
                      lang === 'zh'
                        ? `已跨车合并 ${res.moved_drives} 次行程、${res.moved_charges} 次充电、${res.moved_positions} 个定位点`
                        : `Merged ${res.moved_drives} drives, ${res.moved_charges} charges, ${res.moved_positions} positions`
                    );
                    onCarsChanged?.();
                    await refreshAll();
                  },
                  'MERGE'
                )
              }
              class="button is-small is-danger"
            >
              {t(lang, 'dm.exec_merge')}
            </button>
          </div>
        </details>
      )}

      <dialog ref={dlgRef} class="box" style={{ maxWidth: '480px', width: '90vw' }}>
        {pendingAction && (
          <div>
            <h3 class="title is-6 mb-2">{pendingAction.title}</h3>
            <p class="is-size-7 mb-3">{pendingAction.detail}</p>
            {pendingAction.requirePhrase && (
              <input
                type="text"
                class="input is-small mb-3"
                value={confirmText}
                onInput={(e) => setConfirmText(e.currentTarget.value)}
                placeholder={lang === 'zh' ? `请输入 ${pendingAction.requirePhrase} 确认` : `Type ${pendingAction.requirePhrase} to confirm`}
              />
            )}
            <div class="buttons is-right mb-0">
              <button
                type="button"
                class="button is-small"
                onClick={() => {
                  dlgRef.current?.close();
                  setPendingAction(null);
                }}
              >
                {t(lang, 'common.cancel')}
              </button>
              <button
                type="button"
                disabled={
                  Boolean(pendingAction.requirePhrase) &&
                  confirmText.trim() !== pendingAction.requirePhrase
                }
                onClick={confirmExecute}
                class="button is-small is-link"
              >
                {t(lang, 'dm.confirm')}
              </button>
            </div>
          </div>
        )}
      </dialog>
    </div>
  );
}
